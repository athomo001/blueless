"""Cuánto se recupera de lo borrado y formateado **por Windows**, sobre discos virtuales.

Se exige recuperar todo lo borrado. Tras el formato todavía solo se mide: el resultado
queda en el resumen de la ejecución.

Solo en la integración continua (necesita administrador y una máquina desechable).
Solo escribe en los discos virtuales que ella misma crea.
"""
import hashlib, io, os, random, struct, subprocess, sys, tempfile, zipfile, zlib
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
BLUELESS = RAIZ / "target" / "debug" / "blueless.exe"
LETRA = "S"


def powershell(orden):
    r = subprocess.run(["powershell", "-NoProfile", "-Command", f"$ErrorActionPreference='Stop'; {orden}"],
                       capture_output=True, text=True)
    assert r.returncode == 0, f"{orden}\n{r.stdout}\n{r.stderr}"
    return r.stdout.strip()


def diskpart(*lineas):
    r = subprocess.run(["diskpart"], input="\n".join([*lineas, "exit", ""]), capture_output=True, text=True)
    assert r.returncode == 0, r.stdout


def png(azar):
    def parte(tipo, datos):
        return struct.pack(">I", len(datos)) + tipo + datos + struct.pack(">I", zlib.crc32(tipo + datos))
    filas = b"".join(b"\0" + azar.randbytes(200 * 3) for _ in range(100))
    return (b"\x89PNG\r\n\x1a\n" + parte(b"IHDR", struct.pack(">IIBBBBB", 200, 100, 8, 2, 0, 0, 0))
            + parte(b"IDAT", zlib.compress(filas)) + parte(b"IEND", b""))


def empaquetado(azar):
    datos = io.BytesIO()
    with zipfile.ZipFile(datos, "w") as z:
        z.writestr("dentro.bin", azar.randbytes(30_000))
    return datos.getvalue()


def archivos():
    azar = random.Random(7)
    salida = {}
    for i in range(12):
        carpeta = "Fotos" if i % 2 else "Documentos/2024"
        salida[f"{carpeta}/imagen{i}.png"] = png(azar)
        salida[f"{carpeta}/paquete{i}.zip"] = empaquetado(azar)
    return salida


def huella(datos):
    return hashlib.sha256(datos).hexdigest()


def recuperar(destino, originales):
    """Cuántos salen idénticos, cuántos además con su nombre y cuántos con su ruta.

    Tras un formato, la carpeta de primer nivel estaba en la raíz borrada: por eso
    el nombre y la ruta se miden aparte."""
    r = subprocess.run([BLUELESS, "recover", rf"\\.\{LETRA}:", destino], capture_output=True, text=True,
                       encoding="utf-8", errors="replace")
    assert r.returncode in (0, 5), f"{r.returncode}\n{r.stdout}\n{r.stderr}"
    hallados = {p.relative_to(destino).as_posix(): huella(p.read_bytes())
                for p in destino.rglob("*") if p.is_file() and not p.name.startswith("blueless-")}
    contenidos = set(hallados.values())
    identicos = sum(huella(d) in contenidos for d in originales.values())
    con_ruta = sum(hallados.get(nombre) == huella(d) for nombre, d in originales.items())
    nombrados = {(p.rsplit("/", 1)[-1], h) for p, h in hallados.items()}
    con_nombre = sum((n.rsplit("/", 1)[-1], huella(d)) in nombrados for n, d in originales.items())
    print(f"{destino.name}: {sorted(hallados)[:6]}")
    return identicos, con_nombre, con_ruta


def escribir(originales):
    for nombre, datos in originales.items():
        ruta = Path(f"{LETRA}:/{nombre}")
        ruta.parent.mkdir(parents=True, exist_ok=True)
        ruta.write_bytes(datos)
    powershell(f"Write-VolumeCache -DriveLetter {LETRA}")


def formatear(sistema, cluster=""):
    orden = ["format.com", f"{LETRA}:", f"/FS:{sistema}", "/Q", "/V:PRUEBA", "/X", "/Y"]
    r = subprocess.run(orden + ([f"/A:{cluster}"] if cluster else []), capture_output=True, text=True)
    assert r.returncode == 0, r.stdout


def main():
    if not os.environ.get("GITHUB_ACTIONS"):
        sys.exit("Esta prueba corre en la integración continua (Windows).")
    subprocess.run(["cargo", "build", "--quiet", "-p", "blueless-cli"], cwd=RAIZ, check=True)
    # Con TRIM, el disco virtual pondría a ceros lo borrado, como un SSD.
    subprocess.run(["fsutil", "behavior", "set", "DisableDeleteNotify", "1"], check=True)
    originales = archivos()
    total = len(originales)
    filas = ["| Sistema | Caso | Idénticos | Con su nombre | Con su ruta |", "|---|---|---|---|---|"]
    fallos = []
    with tempfile.TemporaryDirectory(prefix="blueless-formato-", ignore_cleanup_errors=True) as temporal:
        trabajo = Path(temporal)
        for sistema in ("NTFS", "exFAT", "FAT32"):
            disco = trabajo / f"{sistema}.vhdx"
            diskpart(f'create vdisk file="{disco}" maximum=512 type=expandable', "attach vdisk",
                     "create partition primary", f"format fs={sistema} quick unit=4096", f"assign letter={LETRA}")
            try:
                escribir(originales)
                for nombre in originales:
                    Path(f"{LETRA}:/{nombre}").unlink()
                powershell(f"Write-VolumeCache -DriveLetter {LETRA}")
                n, nombre, ruta = recuperar(trabajo / f"{sistema}-borrado", originales)
                filas.append(f"| {sistema} | borrado | {n}/{total} | {nombre}/{total} | {ruta}/{total} |")
                if n != total:
                    fallos.append(f"{sistema} borrado: {n}/{total}")

                # FAT32 en 512 MB no admite 8192: quedarían muy pocos clusters.
                otro = "2048" if sistema == "FAT32" else "8192"
                for caso, cluster in (("formato, mismo cluster", "4096"), ("formato, otro cluster", otro)):
                    formatear(sistema, "4096")
                    escribir(originales)
                    formatear(sistema, cluster)
                    n, nombre, ruta = recuperar(trabajo / f"{sistema}-{cluster}", originales)
                    filas.append(f"| {sistema} | {caso} | {n}/{total} | {nombre}/{total} | {ruta}/{total} |")
            finally:
                diskpart(f'select vdisk file="{disco}"', "detach vdisk")
    tabla = "\n".join(filas)
    print(tabla)
    if resumen := os.environ.get("GITHUB_STEP_SUMMARY"):
        Path(resumen).write_text(f"## Recuperación en Windows\n\n{tabla}\n", encoding="utf-8")
    assert not fallos, fallos


if __name__ == "__main__":
    main()
