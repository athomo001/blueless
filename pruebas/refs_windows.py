"""Los nombres de un volumen ReFS creado por Windows.

Se exige listar lo que existe; de lo borrado solo se mide cuánto sigue apareciendo.
Solo en la integración continua (Windows).
"""
import os, subprocess, sys, tempfile
from pathlib import Path

from formato_windows import BLUELESS, RAIZ, diskpart, powershell

LETRA = "V"


def registro_de_carpeta():
    """Diagnóstico: cómo es de verdad el registro de la carpeta «Fotos» en este ReFS."""
    clave = b"\x30\x00\x02\x00" + "Fotos".encode("utf-16-le")
    vistos = 0
    with open(rf"\\.\{LETRA}:", "rb", buffering=0) as volumen:
        while vistos < 6:
            try:
                trozo = volumen.read(1 << 20)
            except OSError:  # al final de un volumen crudo, leer falla
                break
            if not trozo:
                break
            en = trozo.find(clave)
            while en >= 0 and vistos < 6:
                print(f"antes: {trozo[max(en - 16, 0):en].hex()} clave y después: {trozo[en:en + 112].hex()}")
                vistos += 1
                en = trozo.find(clave, en + 1)


def main():
    if not os.environ.get("GITHUB_ACTIONS"):
        sys.exit("Esta prueba corre en la integración continua (Windows).")
    subprocess.run(["cargo", "build", "--quiet", "-p", "blueless-cli"], cwd=RAIZ, check=True)
    with tempfile.TemporaryDirectory(prefix="blueless-refs-", ignore_cleanup_errors=True) as temporal:
        disco = Path(temporal) / "refs.vhdx"
        diskpart(f'create vdisk file="{disco}" maximum=4096 type=expandable', "attach vdisk",
                 "create partition primary", "format fs=ReFS quick", f"assign letter={LETRA}")
        try:
            assert powershell(f"(Get-Volume -DriveLetter {LETRA}).FileSystem") == "ReFS"
            carpeta = Path(f"{LETRA}:/Fotos")
            carpeta.mkdir()
            quedan = [f"queda{i}.jpg" for i in range(5)]
            borrados = [f"borrado{i}.jpg" for i in range(5)]
            for nombre in quedan + borrados:
                (carpeta / nombre).write_bytes(b"x" * 5000)
            powershell(f"Write-VolumeCache -DriveLetter {LETRA}")
            for nombre in borrados:
                (carpeta / nombre).unlink()
            powershell(f"Write-VolumeCache -DriveLetter {LETRA}")
            r = subprocess.run([BLUELESS, "catalogo", rf"\\.\{LETRA}:"], capture_output=True, text=True,
                               encoding="utf-8", errors="replace")
            print(r.stdout, r.stderr[-2000:])
            assert r.returncode == 0, r.returncode
            faltan = [n for n in quedan + ["Fotos/"] if n not in r.stdout]
            if "Fotos/" in faltan:
                registro_de_carpeta()
            assert not faltan, f"faltan en el catálogo: {faltan}"
            print(f"borrados que aún aparecen: {sum(n in r.stdout for n in borrados)}/{len(borrados)}")
        finally:
            diskpart(f'select vdisk file="{disco}"', "detach vdisk")
    print("bien")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
