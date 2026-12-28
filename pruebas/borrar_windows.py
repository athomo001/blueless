"""`blueless-disk` en Windows, sobre un disco virtual, respondiendo a su pregunta por
una tubería, igual que hace la ventana.

Solo en la integración continua (necesita administrador y una máquina desechable).
Solo borra el disco virtual que ella misma crea.
"""
import os, re, subprocess, sys, tempfile
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
BORRAR = RAIZ / "target" / "debug" / "blueless-disk.exe"


def powershell(orden):
    r = subprocess.run(["powershell", "-NoProfile", "-Command", f"$ErrorActionPreference='Stop'; {orden}"],
                       capture_output=True, text=True)
    assert r.returncode == 0, f"{orden}\n{r.stdout}\n{r.stderr}"
    return r.stdout.strip()


def diskpart(*lineas):
    r = subprocess.run(["diskpart"], input="\n".join([*lineas, "exit", ""]), capture_output=True, text=True)
    assert r.returncode == 0, r.stdout


def borrar(*orden, respuesta=None):
    """Lee hasta la pregunta y contesta; sin `respuesta`, teclea lo que pide."""
    p = subprocess.Popen([BORRAR, *orden], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=subprocess.STDOUT)
    dicho = b""
    while not dicho.endswith("»: ".encode()):
        trozo = p.stdout.read1(4096)
        assert trozo, f"terminó sin preguntar: {dicho.decode(errors='replace')}"
        dicho += trozo
    pide = re.findall("«(.*?)»", dicho.decode(errors="replace"))[-1]
    resto, _ = p.communicate(f"{respuesta or pide}\n".encode(), timeout=600)
    return p.returncode, (dicho + resto).decode(errors="replace")


def main():
    # La prueba busca los mensajes en español y el Windows de la integración está en inglés.
    os.environ["BLUELESS_LANG"] = "es"
    if not os.environ.get("GITHUB_ACTIONS"):
        sys.exit("Esta prueba corre en la integración continua (Windows).")
    subprocess.run(["cargo", "build", "--quiet", "-p", "blueless-disk"], cwd=RAIZ, check=True)
    with tempfile.TemporaryDirectory(prefix="blueless-borrar-", ignore_cleanup_errors=True) as temporal:
        disco = Path(temporal) / "disco.vhdx"
        diskpart(f'create vdisk file="{disco}" maximum=256 type=expandable', "attach vdisk",
                 "create partition primary", "format fs=ntfs quick", "assign letter=R")
        try:
            numero = powershell("(Get-Partition -DriveLetter R).DiskNumber")
            testigo = Path("R:/testigo.txt")

            testigo.write_text("datos")
            codigo, dicho = borrar("rapido", "R:", respuesta="otra cosa")
            assert codigo != 0 and "cancelado" in dicho and testigo.exists(), dicho

            for orden in ("rapido", "seguro"):
                testigo.write_text("datos")
                codigo, dicho = borrar(orden, "R:")
                # Un disco virtual cuenta como delgado y Windows no le hace el formato
                # completo: ahí se exige que se diga qué hacer.
                if orden == "seguro" and "thinly provisioned" in dicho:
                    assert codigo != 0 and "usa «ceros»" in dicho and testigo.exists(), dicho
                    print("AVISO: el formato seguro no se pudo probar (volumen delgado).")
                    continue
                assert codigo == 0, dicho
                assert not testigo.exists(), f"«{orden}» no formateó"

            # Clonado: se copia este disco encima de otro virtual del mismo tamaño.
            otro = Path(temporal) / "otro.vhdx"
            diskpart(f'create vdisk file="{otro}" maximum=256 type=expandable', "attach vdisk")
            try:
                destino = powershell(f"(Get-DiskImage -ImagePath '{otro}' | Get-Disk).Number")
                codigo, dicho = borrar("clonar", rf"\\.\PhysicalDrive{numero}", destino)
                assert codigo == 0 and "verificado" in dicho, dicho
            finally:
                diskpart(f'select vdisk file="{otro}"', "detach vdisk")

            codigo, dicho = borrar("ceros", numero)
            assert codigo == 0 and "Verificado" in dicho, dicho
        finally:
            diskpart(f'select vdisk file="{disco}"', "detach vdisk")
    print("Windows: confirmación, formato rápido, ceros y clonado, correctos.")


if __name__ == "__main__":
    main()
