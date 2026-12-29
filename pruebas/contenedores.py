"""Discos virtuales y E01 hechos por `qemu-img` y `libewf`: lo que lee Blueless tiene
que ser idéntico al original, y los E01 de Blueless tienen que abrirlos ellos.

Solo Linux, en la integración continua.
"""
import os, random, subprocess, sys, tempfile
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
BLUELESS = RAIZ / "target" / "debug" / "blueless"


def correr(*orden):
    r = subprocess.run([str(a) for a in orden], capture_output=True, text=True)
    assert r.returncode == 0, f"{orden}: {r.stdout[-2000:]}{r.stderr[-2000:]}"


def main():
    if sys.platform != "linux" or not os.environ.get("GITHUB_ACTIONS"):
        sys.exit("Esta prueba corre en la integración continua (Linux).")
    subprocess.run(["cargo", "build", "--quiet", "-p", "blueless-cli"], cwd=RAIZ, check=True)
    azar = random.Random(19)
    fallos = []
    with tempfile.TemporaryDirectory(prefix="blueless-discos-") as temporal:
        trabajo = Path(temporal)
        # Zonas con datos que no comprimen, texto y huecos.
        datos = bytearray(64 << 20)
        datos[0:3 << 20] = azar.randbytes(3 << 20)
        datos[20 << 20:21 << 20] = b"blueless" * (1 << 17)
        datos[-70000:] = azar.randbytes(70000)
        crudo = trabajo / "crudo.img"
        crudo.write_bytes(datos)

        def comparar(nombre, disco):
            copia = trabajo / f"{nombre}.img"
            try:
                correr(BLUELESS, "image", disco, copia)
                assert copia.read_bytes() == datos, "la copia difiere del original"
                print(f"{nombre}: idéntico")
            except AssertionError as e:
                fallos.append(f"{nombre}: {e}")

        for nombre, formato, opciones in (
            ("vhd", "vpc", ["-o", "force_size=on"]),
            ("vhd-fijo", "vpc", ["-o", "subformat=fixed,force_size=on"]),
            ("vhdx", "vhdx", []),
            ("vmdk", "vmdk", []),
            ("qcow2", "qcow2", []),
            ("qcow2-comprimido", "qcow2", ["-c"]),
            ("vdi", "vdi", []),
        ):
            disco = trabajo / f"disco-{nombre}"
            correr("qemu-img", "convert", "-f", "raw", "-O", formato, *opciones, crudo, disco)
            comparar(nombre, disco)

        ajeno = trabajo / "ajeno"
        correr("ewfacquire", "-u", "-t", ajeno, "-f", "encase6", "-c", "deflate:fast", "-S", "7EiB", crudo)
        comparar("e01-libewf", f"{ajeno}.E01")
        correr("ewfacquire", "-u", "-t", trabajo / "partes", "-f", "encase6", "-S", "2MiB", crudo)
        comparar("e01-en-partes", trabajo / "partes.E01")

        nuestro = trabajo / "nuestro.E01"
        try:
            correr(BLUELESS, "image", crudo, nuestro)
            assert nuestro.stat().st_size < len(datos) // 2, "no comprimió"
            correr("ewfverify", "-d", "sha1", nuestro)
            correr("ewfexport", "-u", "-t", trabajo / "vuelta", "-f", "raw", nuestro)
            # ewfexport deja además un `.info` con el mismo principio de nombre.
            exportados = {p.name: p.stat().st_size for p in trabajo.glob("vuelta*")}
            vuelta = trabajo / "vuelta.raw"
            leido = vuelta.read_bytes() if vuelta.is_file() else b""
            primero = next((i for i, (a, b) in enumerate(zip(leido, datos)) if a != b), None)
            assert leido == datos, f"libewf no lee lo mismo: {exportados}, primera diferencia en {primero}"
            comparar("e01-propio", nuestro)
            print("libewf abre el E01 de Blueless")
        except AssertionError as e:
            fallos.append(f"E01 propio: {e}")
    print("\n".join(fallos) or "bien")
    sys.exit(1 if fallos else 0)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
