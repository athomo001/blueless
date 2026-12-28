"""`blueless versiones`: recupera de una instantánea de Windows lo borrado después.

Solo en la integración continua. Solo escribe en el disco virtual que ella misma crea.
"""
import os, subprocess, sys, tempfile
from pathlib import Path

from formato_windows import BLUELESS, RAIZ, diskpart, powershell

# Otra letra que las demás pruebas: si alguna dejó su disco puesto, no se mezclan.
LETRA = "T"


def main():
    if not os.environ.get("GITHUB_ACTIONS"):
        sys.exit("Esta prueba corre en la integración continua (Windows).")
    subprocess.run(["cargo", "build", "--quiet", "-p", "blueless-cli"], cwd=RAIZ, check=True)
    with tempfile.TemporaryDirectory(prefix="blueless-versiones-", ignore_cleanup_errors=True) as temporal:
        trabajo = Path(temporal)
        disco = trabajo / "v.vhdx"
        diskpart(f'create vdisk file="{disco}" maximum=1024 type=expandable', "attach vdisk",
                 "create partition primary", "format fs=ntfs quick", f"assign letter={LETRA}")
        try:
            borrado = Path(f"{LETRA}:/Documentos/informe.txt")
            borrado.parent.mkdir()
            borrado.write_bytes(b"antes " * 5000)
            powershell(f"Write-VolumeCache -DriveLetter {LETRA}")
            powershell("$r = Invoke-CimMethod -ClassName Win32_ShadowCopy -MethodName Create "
                       f"-Arguments @{{Volume='{LETRA}:\\'}}; if ($r.ReturnValue) {{ throw $r.ReturnValue }}")
            borrado.unlink()
            destino = trabajo / "salida"
            r = subprocess.run([BLUELESS, "versiones", f"{LETRA}:", destino], capture_output=True,
                               text=True, encoding="utf-8", errors="replace")
            print(r.stdout, r.stderr)
            assert r.returncode in (0, 5), r.returncode
            copias = list(destino.rglob("informe.txt"))
            assert [c.read_bytes() for c in copias] == [b"antes " * 5000], copias
        finally:
            diskpart(f'select vdisk file="{disco}"', "detach vdisk")


if __name__ == "__main__":
    main()
