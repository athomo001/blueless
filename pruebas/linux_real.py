"""Lo propio de Linux, sobre un disco de mentira (un dispositivo `loop`): la lista de
discos, que no se guarde en lo que se recupera y el borrado de discos.

Solo Linux, con sudo: pensada para la integración continua (una máquina desechable).
Solo escribe en el dispositivo `loop` que ella misma crea.
"""
import os, subprocess, sys, tempfile
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
BIN = RAIZ / "target" / "debug"


def sudo(*orden, entrada=None):
    return subprocess.run(["sudo", "env", "BLUELESS_LANG=es", *map(str, orden)], input=entrada, capture_output=True, text=True)


def bien(*orden, entrada=None):
    r = sudo(*orden, entrada=entrada)
    assert r.returncode == 0, f"{orden}: {r.returncode}\n{r.stdout}\n{r.stderr}"
    sudo("udevadm", "settle")
    return r.stdout


def main():
    if sys.platform != "linux":
        sys.exit("Esta prueba corre en la integración continua (Linux).")
    subprocess.run(["cargo", "build", "--quiet"], cwd=RAIZ, check=True)
    blueless, borrar = BIN / "blueless", BIN / "blueless-disk"
    with tempfile.TemporaryDirectory(prefix="blueless-linux-") as temporal:
        trabajo = Path(temporal)
        imagen, montaje = trabajo / "disco.img", trabajo / "mnt"
        montaje.mkdir()
        with open(imagen, "wb") as f:
            f.truncate(64 << 20)
        disco = bien("losetup", "-f", "--show", imagen).strip()
        confirmar = f"DISCO {disco}\n"  # un `loop` no tiene número de serie
        try:
            bien("mkfs.ext4", "-q", "-F", disco)
            assert disco in bien(blueless, "list")

            bien("mount", disco, montaje)
            try:
                bien("cp", RAIZ / "README.md", montaje)
                bien("sync")
                dentro = sudo(blueless, "recover", disco, montaje / "salida", "--rapido")
                assert dentro.returncode == 4, f"dejó guardar en el origen: {dentro.stderr}"
                # Fuera del disco sí, y lo creado queda a nombre de quien usó sudo.
                fuera = trabajo / "salida"
                bien(blueless, "recover", disco, fuera, "--rapido")
                assert (fuera / "blueless-reporte.csv").stat().st_uid == os.getuid()
                montado = sudo(borrar, "ceros", disco, entrada=confirmar)
                assert montado.returncode != 0 and "montado" in montado.stderr, montado.stderr
            finally:
                bien("umount", montaje)

            no = sudo(borrar, "ceros", disco, entrada="otra cosa\n")
            assert no.returncode != 0 and "cancelado" in no.stderr, no.stderr
            assert any(imagen.read_bytes()), "borró sin confirmación"

            bien(borrar, "ceros", disco, entrada=confirmar)
            assert not any(imagen.read_bytes()), "quedaron datos tras «ceros»"

            for orden in ("rapido", "seguro"):
                bien("mkfs.ext4", "-q", "-F", disco)
                bien(borrar, orden, disco, entrada=confirmar)
                assert bien("blkid", "-o", "value", "-s", "TYPE", disco).strip() == "ext4"

            # Clonado: el destino queda igual que el origen, sin restos de antes.
            otra = trabajo / "otro.img"
            otra.write_bytes(b"\xff" * (64 << 20))
            otro = bien("losetup", "-f", "--show", otra).strip()
            try:
                bien(borrar, "clonar", disco, otro, entrada=f"DISCO {otro}\n")
                assert otra.read_bytes() == imagen.read_bytes(), "el clon no es igual"
            finally:
                sudo("losetup", "-d", otro)
        finally:
            sudo("losetup", "-d", disco)
    print("Linux: lista, destino seguro, borrado y clonado, correctos.")


if __name__ == "__main__":
    main()
