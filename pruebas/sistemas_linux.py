"""XFS, Btrfs, HFS+, LVM y RAID hechos por Linux: se escribe, se borra y se mide lo
que Blueless recupera.

Solo Linux con sudo, en la integración continua. Trabaja con imágenes en una carpeta
temporal y dispositivos `loop` sobre ellas; no toca ningún disco.
"""
import re, hashlib, os, random, subprocess, sys, tempfile
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
BLUELESS = RAIZ / "target" / "debug" / "blueless"
MARCAS = (".dañado", ".dudoso", ".parcial", ".incompleto")


def sudo(*orden):
    r = subprocess.run(["sudo", *map(str, orden)], capture_output=True, text=True)
    if r.returncode:
        raise RuntimeError(f"{orden}: {r.stdout}{r.stderr}")
    return r.stdout.strip()


def imagen(ruta, megas):
    with open(ruta, "wb") as f:
        f.truncate(megas << 20)
    return ruta


def archivos():
    azar = random.Random(11)
    return {
        "carta.txt": b"una carta corta\n" * 20,
        "foto.bin": azar.randbytes(200_000),
        "fotos/viaje/grande.bin": azar.randbytes(3 << 20),
        "fotos/nota.txt": b"hola\n",
    }


def registros_hfs(imagen, originales):
    """Nombres cuyo registro de catálogo sigue entero en la imagen. Se mira sin usar
    Blueless: sin registro no hay nada que recuperar, y con él, Blueless debe hallarlo."""
    datos, enteros = Path(imagen).read_bytes(), []
    for nombre, contenido in originales.items():
        hoja = nombre.rsplit("/", 1)[-1]
        marca = len(hoja).to_bytes(2, "big") + hoja.encode("utf-16-be") + b"\x00\x02"
        en = datos.find(marca)
        while en >= 0:
            registro = datos[en + len(marca) - 2:][:248]
            if (int.from_bytes(registro[88:96], "big") == len(contenido)
                    and int.from_bytes(registro[108:112], "big")):
                enteros.append(nombre)
                break
            en = datos.find(marca, en + 1)
    return enteros


def escribir_y_borrar(trabajo, dispositivo, opciones=(), antes=None):
    """Escribe, cierra, vuelve a abrir, borra y cierra."""
    montaje, origen = trabajo / "montaje", trabajo / "origen"
    montaje.mkdir(exist_ok=True)
    for nombre, datos in archivos().items():
        (origen / nombre).parent.mkdir(parents=True, exist_ok=True)
        (origen / nombre).write_bytes(datos)
    for borrar in (False, True):
        sudo("mount", *opciones, dispositivo, montaje)
        try:
            if borrar:
                if antes:
                    antes(montaje)
                sudo("rm", "-r", montaje / "carta.txt", montaje / "foto.bin", montaje / "fotos")
            else:
                sudo("cp", "-r", f"{origen}/.", montaje)
            sudo("sync")
        finally:
            sudo("umount", montaje)


CLAVE = "una clave de prueba"


def luks(trabajo, *opciones):
    img = imagen(trabajo / "cifrado.img", 96)

    def cryptsetup(*orden):
        subprocess.run(["sudo", "cryptsetup", "--batch-mode", *map(str, orden)], input=CLAVE,
                       text=True, check=True, capture_output=True)

    cryptsetup("luksFormat", *opciones, img, "-")
    cryptsetup("open", "--key-file", "-", img, "bluelessluks")
    try:
        sudo("mkfs.ext4", "-q", "-F", "/dev/mapper/bluelessluks")
        escribir_y_borrar(trabajo, "/dev/mapper/bluelessluks")
    finally:
        sudo("cryptsetup", "close", "bluelessluks")
    return f"luks:{img}"


def medir(trabajo, fuente, relleno):
    """(idénticos, con su ruta, falsos buenos). `relleno`: se admiten ceros al final."""
    salida = trabajo / "salida"
    r = subprocess.run([BLUELESS, "recover", fuente, salida, "--rapido"],
                       input=f"{CLAVE}\n", capture_output=True, text=True, encoding="utf-8", errors="replace")
    print(r.stdout[-3000:], r.stderr[-2000:])
    assert r.returncode in (0, 5), f"salió con {r.returncode}"
    hallados = {p.relative_to(salida).as_posix(): p.read_bytes() for p in salida.rglob("*")
                if p.is_file() and not p.name.startswith("blueless-")}

    def es(datos, original):
        if relleno:
            return datos.startswith(original) and not datos[len(original):].strip(b"\0")
        return datos == original

    originales = archivos()
    iguales = [n for n, d in originales.items() if any(es(h, d) for h in hallados.values())]
    # En un conjunto puede haber una carpeta por volumen delante.
    con_ruta = [n for n, d in originales.items()
                if any((p == n or p.endswith(f"/{n}")) and es(h, d) for p, h in hallados.items())]
    # «comprobado» es lo que no lleva marca: aquí se vigila que no sea contenido ajeno.
    falsos = [p for p, h in hallados.items()
              if not p.endswith(MARCAS) and not any(es(h, d) for d in originales.values())]
    return len(iguales), len(con_ruta), falsos


def sistema(trabajo, mkfs, megas, opciones=()):
    img = imagen(trabajo / "disco.img", megas)
    subprocess.run([*mkfs, img], check=True, capture_output=True)
    montar = ("-o", ",".join(["loop", *opciones]))
    if mkfs[0] != "mkfs.xfs":
        escribir_y_borrar(trabajo, img, montar)
        return img
    # Diagnóstico: dónde estaba cada archivo y cómo queda su inodo al borrarlo.
    inodos, tramos = [], []

    def mirar(montaje):
        for ruta in sorted(montaje.rglob("*")):
            inodos.append(ruta.stat().st_ino)
            print(ruta.relative_to(montaje), inodos[-1])
            if ruta.is_file():
                mapa = sudo("xfs_bmap", "-v", ruta)
                print(mapa)
                if ruta.name == "grande.bin":
                    # «…: 164032..170175  1 (192..6335)  6144», en sectores de 512.
                    tramos.extend(re.findall(r"\s(\d+)\s+\((\d+)\.\.\d+\)\s+(\d+)", mapa))

    escribir_y_borrar(trabajo, img, montar, mirar)
    # Diagnóstico: ¿queda en algún sitio (diario incluido) el tramo del archivo grande?
    datos = img.read_bytes()
    bloque, bits = int.from_bytes(datos[4:8], "big"), datos[124]
    for grupo, desde, largo in tramos:
        inicio = int(grupo) << bits | int(desde) * 512 // bloque
        marca = (inicio << 21 | int(largo) * 512 // bloque).to_bytes(16, "big")
        donde, en = [], datos.find(marca)
        while en >= 0 and len(donde) < 20:
            donde.append(en)
            en = datos.find(marca, en + 1)
        print(f"tramo de grande.bin ({marca.hex()}) en los bytes: {donde}")
    for inodo in inodos:
        print(f"-- inodo {inodo}")
        print(sudo("xfs_db", "-r", "-c", f"inode {inodo}", "-c", "type data", "-c", "print", img))
    return img


def bucles(trabajo, cuantos, megas):
    imagenes = [imagen(trabajo / f"d{i}.img", megas) for i in range(cuantos)]
    return imagenes, [sudo("losetup", "--find", "--show", i) for i in imagenes]


def conjunto(imagenes):
    return "conjunto:" + ",".join(map(str, imagenes))


def raid(trabajo, nivel, cuantos, faltan=0):
    imagenes, discos = bucles(trabajo, cuantos, 64)
    md = "/dev/md/blueless"
    try:
        sudo("mdadm", "--create", md, "--run", "--metadata=1.2", f"--level={nivel}",
             f"--raid-devices={cuantos}", *([] if nivel == 1 else ["--chunk=64"]), *discos)
        try:
            subprocess.run(["sudo", "mdadm", "--wait", md], capture_output=True)
            sudo("mkfs.ext4", "-q", "-F", md)
            escribir_y_borrar(trabajo, md)
        finally:
            sudo("mdadm", "--stop", md)
    finally:
        for d in discos:
            sudo("losetup", "-d", d)
    return conjunto(imagenes[faltan:])


def lvm(trabajo, cuantos):
    imagenes, discos = bucles(trabajo, cuantos, 64)
    try:
        sudo("pvcreate", "-ff", "-y", *discos)
        sudo("vgcreate", "bluelessvg", *discos)
        try:
            sudo("lvcreate", "-y", "-l", "100%FREE", "-n", "datos", "bluelessvg")
            sudo("mkfs.ext4", "-q", "-F", "/dev/bluelessvg/datos")
            escribir_y_borrar(trabajo, "/dev/bluelessvg/datos")
        finally:
            # Las imágenes conservan sus metadatos: con soltar los bucles basta.
            sudo("vgchange", "-an", "bluelessvg")
    finally:
        for d in discos:
            sudo("losetup", "-d", d)
    return imagenes[0] if cuantos == 1 else conjunto(imagenes)


CASOS = {
    "XFS": (lambda t: sistema(t, ["mkfs.xfs", "-q", "-f"], 320), True),
    "Btrfs": (lambda t: sistema(t, ["mkfs.btrfs", "-q", "-f"], 256), False),
    "HFS+": (lambda t: sistema(t, ["mkfs.hfsplus"], 64, ["force", "rw"]), False),
    "LUKS1": (lambda t: luks(t, "--type", "luks1"), False),
    "LUKS2 argon2id": (lambda t: luks(t, "--type", "luks2", "--pbkdf", "argon2id", "--pbkdf-memory",
                                      "65536", "--pbkdf-force-iterations", "4"), False),
    "LUKS2 sector 4096": (lambda t: luks(t, "--type", "luks2", "--pbkdf", "pbkdf2",
                                         "--sector-size", "4096"), False),
    "LVM, un disco": (lambda t: lvm(t, 1), False),
    "LVM, dos discos": (lambda t: lvm(t, 2), False),
    "RAID 0": (lambda t: raid(t, 0, 2), False),
    "RAID 1": (lambda t: raid(t, 1, 2), False),
    "RAID 5": (lambda t: raid(t, 5, 3), False),
    "RAID 5 sin un disco": (lambda t: raid(t, 5, 3, faltan=1), False),
    "RAID 6": (lambda t: raid(t, 6, 4), False),
    "RAID 10": (lambda t: raid(t, 10, 4), False),
}


def main():
    if sys.platform != "linux" or not os.environ.get("GITHUB_ACTIONS"):
        sys.exit("Esta prueba corre en la integración continua (Linux).")
    subprocess.run(["cargo", "build", "--quiet", "-p", "blueless-cli"], cwd=RAIZ, check=True)
    total = len(archivos())
    filas, fallos = ["| Caso | Idénticos | Con su ruta | Nota |", "|---|---|---|---|"], []
    for nombre, (crear, relleno) in CASOS.items():
        with tempfile.TemporaryDirectory(prefix="blueless-fs-", ignore_cleanup_errors=True) as temporal:
            trabajo = Path(temporal)
            print(f"== {nombre}", flush=True)
            try:
                fuente = crear(trabajo)
            except (RuntimeError, subprocess.CalledProcessError) as e:
                # Sin el módulo del núcleo no hay prueba, y eso no es culpa de Blueless.
                filas.append(f"| {nombre} | – | – | no se pudo preparar |")
                print(e)
                if nombre != "HFS+":
                    fallos.append(f"{nombre}: no se pudo preparar")
                continue
            try:
                iguales, con_ruta, falsos = medir(trabajo, fuente, relleno)
            except AssertionError as e:
                iguales, con_ruta, falsos = 0, 0, []
                print(e)
            nota = ""
            # El controlador de Linux no lleva diario en HFS+: puede no dejar ningún rastro.
            if nombre == "HFS+" and not iguales and not registros_hfs(fuente, archivos()):
                nota = "el sistema no dejó ningún registro entero"
            filas.append(f"| {nombre} | {iguales}/{total} | {con_ruta}/{total} | {nota} |")
            if not iguales and not nota:
                fallos.append(f"{nombre}: no recuperó nada")
            if falsos:
                fallos.append(f"{nombre}: contenido ajeno entregado como bueno {falsos}")
    tabla = "\n".join(filas)
    print(tabla)
    if resumen := os.environ.get("GITHUB_STEP_SUMMARY"):
        Path(resumen).write_text(f"## Sistemas de Linux\n\n{tabla}\n", encoding="utf-8")
    print("\n".join(fallos) or "bien")
    sys.exit(1 if fallos else 0)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
