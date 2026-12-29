"""El catálogo de borrados sobre un NTFS de Windows con su diario de cambios.

Solo en la integración continua (Windows).
"""
import os, subprocess, sys, tempfile
from pathlib import Path

from formato_windows import BLUELESS, RAIZ, diskpart, powershell

LETRA = "U"  # S y T las acaban de usar las otras pruebas.


def main():
    if not os.environ.get("GITHUB_ACTIONS"):
        sys.exit("Esta prueba corre en la integración continua (Windows).")
    subprocess.run(["cargo", "build", "--quiet", "-p", "blueless-cli"], cwd=RAIZ, check=True)
    with tempfile.TemporaryDirectory(prefix="blueless-usn-", ignore_cleanup_errors=True) as temporal:
        disco = Path(temporal) / "usn.vhdx"
        diskpart(f'create vdisk file="{disco}" maximum=256 type=expandable', "attach vdisk",
                 "create partition primary", "format fs=NTFS quick", f"assign letter={LETRA}")
        try:
            assert powershell(f"(Get-Volume -DriveLetter {LETRA}).FileSystem") == "NTFS"
            powershell(f"fsutil usn createjournal m=8388608 a=1048576 {LETRA}:")
            carpeta = Path(f"{LETRA}:/Fotos")
            carpeta.mkdir()
            nombres = [f"viaje{i}.jpg" for i in range(5)]
            for nombre in nombres:
                (carpeta / nombre).write_bytes(b"x" * 5000)
            for nombre in nombres:
                (carpeta / nombre).unlink()
            powershell(f"Write-VolumeCache -DriveLetter {LETRA}")
            r = subprocess.run([BLUELESS, "catalogo", rf"\\.\{LETRA}:"], capture_output=True, text=True,
                               encoding="utf-8", errors="replace")
            print(r.stdout, r.stderr[-2000:])
            assert r.returncode == 0, r.returncode
            faltan = [n for n in nombres if f"Fotos/{n}" not in r.stdout]
            assert not faltan, f"faltan en el catálogo: {faltan}"
        finally:
            diskpart(f'select vdisk file="{disco}"', "detach vdisk")
    print("bien")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
