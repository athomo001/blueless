"""Se borra el arranque de volúmenes recién creados, o la GPT de un disco, se repone y se deshace.

Solo en la integración continua (Linux). Trabaja sobre archivos, sin sudo.
"""
import os, subprocess, sys, tempfile
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
DISCO = RAIZ / "target" / "debug" / "blueless-disk"


def main():
    if sys.platform != "linux" or not os.environ.get("GITHUB_ACTIONS"):
        sys.exit("Esta prueba corre en la integración continua (Linux).")
    subprocess.run(["cargo", "build", "--quiet", "-p", "blueless-disk"], cwd=RAIZ, check=True)
    fallos = []
    casos = {
        "FAT32": (64, ["mkfs.vfat", "-F", "32"]),
        "exFAT": (64, ["mkfs.exfat"]),
        "NTFS": (32, ["mkntfs", "-F", "-Q", "-q", "-s", "512"]),
        "GPT": (32, ["sfdisk"]),
    }
    entorno = {**os.environ, "BLUELESS_LANG": "es"}
    for nombre, (megas, mkfs) in casos.items():
        with tempfile.TemporaryDirectory(prefix="blueless-arranque-") as temporal:
            imagen, diario = Path(temporal) / "volumen.img", Path(temporal) / "diario"
            with open(imagen, "wb") as f:
                f.truncate(megas << 20)
            entrada = b"label: gpt\n,8M\n,\n" if nombre == "GPT" else None
            subprocess.run([*mkfs, imagen], input=entrada, check=True, capture_output=True)
            sano = imagen.read_bytes()
            # De la GPT se borran la cabecera y la tabla; el MBR protector se conserva.
            a, b = (512, 34 * 512) if nombre == "GPT" else (0, 512)
            roto = sano[:a] + bytes(b - a) + sano[b:]
            imagen.write_bytes(roto)
            try:
                for orden, palabra, esperado in (("arranque", "REPARAR", sano), ("deshacer", "DESHACER", roto)):
                    r = subprocess.run([DISCO, orden, imagen, diario], input=f"{palabra}\n",
                                       capture_output=True, text=True, env=entorno)
                    print(r.stdout, r.stderr)
                    assert r.returncode == 0, f"{orden} salió con {r.returncode}"
                    assert imagen.read_bytes() == esperado, f"{orden} no dejó el volumen como debía"
                print(f"{nombre}: repuesto y deshecho")
            except AssertionError as e:
                fallos.append(f"{nombre}: {e}")
    print("\n".join(fallos) or "bien")
    sys.exit(1 if fallos else 0)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
