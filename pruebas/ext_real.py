"""Crea volúmenes ext2, ext3 y ext4 con el controlador de Linux, borra archivos y
comprueba lo que Blueless recupera.

Solo Linux, con sudo: pensada para la integración continua (una máquina desechable).
Trabaja con imágenes en una carpeta temporal; no toca ningún disco.
"""
import hashlib, os, random, subprocess, sys, tempfile
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent


def sudo(*orden):
    subprocess.run(["sudo", *map(str, orden)], check=True, capture_output=True)


def crear(trabajo, tipo):
    """Devuelve la imagen y {ruta: sha256} de lo borrado."""
    imagen, origen, montaje = trabajo / f"{tipo}.img", trabajo / f"{tipo}-origen", trabajo / f"{tipo}-mnt"
    with open(imagen, "wb") as f:
        f.truncate(64 << 20)
    subprocess.run([f"mkfs.{tipo}", "-q", "-F", imagen], check=True, capture_output=True)
    random.seed(tipo)
    archivos = {
        "carta.txt": random.randbytes(3000),
        "foto.bin": random.randbytes(200_000),
        "fotos/viaje/grande.bin": random.randbytes(5 << 20),
        "fotos/nota.txt": b"hola\n",
    }
    for nombre, datos in archivos.items():
        ruta = origen / nombre
        ruta.parent.mkdir(parents=True, exist_ok=True)
        ruta.write_bytes(datos)
    montaje.mkdir()
    # Primero se escriben y se cierra el volumen; el borrado llega después.
    sudo("mount", "-o", "loop", imagen, montaje)
    try:
        sudo("cp", "-r", f"{origen}/.", montaje)
        sudo("sync")
    finally:
        sudo("umount", montaje)
    sudo("mount", "-o", "loop", imagen, montaje)
    try:
        sudo("rm", "-r", montaje / "carta.txt", montaje / "foto.bin", montaje / "fotos")
        sudo("sync")
    finally:
        sudo("umount", montaje)
    return imagen, {n: hashlib.sha256(d).hexdigest() for n, d in archivos.items()}


def main():
    if sys.platform != "linux":
        sys.exit("Esta prueba corre en la integración continua (Linux).")
    subprocess.run(["cargo", "build", "--quiet"], cwd=RAIZ, check=True)
    exe = RAIZ / "target" / "debug" / "blueless"
    huella = lambda p: hashlib.sha256(p.read_bytes()).hexdigest()
    fallos = []
    with tempfile.TemporaryDirectory(prefix="blueless-ext-") as temporal:
        trabajo = Path(temporal)
        for tipo in ("ext2", "ext3", "ext4"):
            imagen, archivos = crear(trabajo, tipo)
            salida, antes = trabajo / tipo, huella(imagen)
            corrida = subprocess.run([exe, "recover", imagen, salida, "--rapido"],
                                     capture_output=True, text=True, encoding="utf-8")
            assert corrida.returncode in (0, 5), corrida.stderr
            assert huella(imagen) == antes, "¡el origen cambió!"
            marcas = (".dañado", ".dudoso", ".parcial", ".incompleto")
            hallados = {p.relative_to(salida).as_posix(): p for p in salida.rglob("*")
                        if p.is_file() and not p.name.startswith("blueless-")}
            falsos = [n for n, p in hallados.items()
                      if not n.endswith(marcas) and huella(p) not in archivos.values()]
            iguales = [n for n, sha in archivos.items() if n in hallados and huella(hallados[n]) == sha]
            print(f"{tipo}: con su nombre e idénticos {len(iguales)}/{len(archivos)}  "
                  f"faltan {sorted(set(archivos) - set(iguales))}  falsos buenos {falsos}")
            print("    entregados:", sorted(hallados))
            if falsos:
                fallos.append(f"{tipo}: contenido malo entregado como bueno")
            # ext2 no tiene journal: el kernel borra el mapa y no queda de dónde sacarlo.
            if tipo != "ext2" and len(iguales) != len(archivos):
                fallos.append(f"{tipo}: faltan archivos o su ruta")
    print("\n".join(fallos) or "bien")
    sys.exit(1 if fallos else 0)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
