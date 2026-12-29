"""APFS y HFS+ hechos por macOS: se escribe, se borra y se mide lo que Blueless recupera.

Solo en la integración continua. Trabaja con una imagen propia en una carpeta temporal.
"""
import hashlib, os, random, subprocess, sys, tempfile
from pathlib import Path

from sistemas_linux import registros_hfs

RAIZ = Path(__file__).resolve().parent.parent


def correr(*orden):
    subprocess.run([str(a) for a in orden], check=True, capture_output=True)


def main():
    if sys.platform != "darwin" or not os.environ.get("GITHUB_ACTIONS"):
        sys.exit("Esta prueba corre en la integración continua (macOS).")
    correr("cargo", "build", "--quiet", "--manifest-path", RAIZ / "Cargo.toml", "-p", "blueless-cli")
    azar = random.Random(13)
    archivos = {"carta.txt": b"una carta\n" * 100, "fotos/foto.bin": azar.randbytes(300_000)}
    fallos = [f for f in (probar(archivos, "APFS"), probar(archivos, "Journaled HFS+")) if f]
    assert not fallos, fallos


def probar(archivos, sistema):
    """None si salió bien; si no, qué falló."""
    with tempfile.TemporaryDirectory(prefix="blueless-mac-", ignore_cleanup_errors=True) as temporal:
        trabajo = Path(temporal)
        imagen, montaje, salida = trabajo / "disco.dmg", trabajo / "montaje", trabajo / "salida"
        correr("hdiutil", "create", "-size", "200m", "-fs", sistema, "-layout", "NONE",
               "-type", "UDIF", "-volname", "Blueless", imagen)
        montaje.mkdir()
        for borrar in (False, True):
            correr("hdiutil", "attach", imagen, "-nobrowse", "-mountpoint", montaje)
            try:
                for nombre, datos in archivos.items():
                    ruta = montaje / nombre
                    if borrar:
                        ruta.unlink()
                    else:
                        ruta.parent.mkdir(exist_ok=True)
                        ruta.write_bytes(datos)
                correr("sync")
            finally:
                correr("hdiutil", "detach", montaje, "-force")
        r = subprocess.run([RAIZ / "target" / "debug" / "blueless", "recover", imagen, salida, "--rapido"],
                           capture_output=True, text=True, encoding="utf-8", errors="replace")
        print(r.stdout, r.stderr)
        if r.returncode not in (0, 5):
            return f"{sistema}: salió con {r.returncode}"
        huellas = {hashlib.sha256(p.read_bytes()).hexdigest() for p in salida.rglob("*") if p.is_file()}
        iguales = [n for n, d in archivos.items() if hashlib.sha256(d).hexdigest() in huellas]
        print(f"{sistema}: idénticos {len(iguales)}/{len(archivos)}")
        if iguales:
            return None
        if sistema != "APFS" and not registros_hfs(imagen, archivos):
            print(f"{sistema}: no quedó ningún registro entero")
            return None
        return f"{sistema}: no recuperó nada"


if __name__ == "__main__":
    main()
