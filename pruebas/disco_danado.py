"""Imagen de un disco con sectores ilegibles (IM-06, simulados con device-mapper).

Solo Linux con sudo, en la integración continua. Trabaja sobre un `loop` propio.
"""
import os, random, subprocess, sys, tempfile
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
BLUELESS = RAIZ / "target" / "debug" / "blueless"
SECTORES = 32 << 11  # 32 MiB
MALO, CUANTOS = 20000, 8  # alineado a 4 KiB


def sudo(*orden):
    return subprocess.run(["sudo", *map(str, orden)], check=True, capture_output=True, text=True).stdout.strip()


def main():
    if sys.platform != "linux" or not os.environ.get("GITHUB_ACTIONS"):
        sys.exit("Esta prueba corre en la integración continua (Linux).")
    subprocess.run(["cargo", "build", "--quiet", "-p", "blueless-cli"], cwd=RAIZ, check=True)
    datos = random.Random(17).randbytes(SECTORES * 512)
    with tempfile.TemporaryDirectory(prefix="blueless-malo-", ignore_cleanup_errors=True) as temporal:
        origen, copia = Path(temporal) / "origen.img", Path(temporal) / "copia.img"
        origen.write_bytes(datos)
        bucle = sudo("losetup", "--find", "--show", "--read-only", origen)
        try:
            resto = MALO + CUANTOS
            tabla = (f"0 {MALO} linear {bucle} 0\n{MALO} {CUANTOS} error\n"
                     f"{resto} {SECTORES - resto} linear {bucle} {resto}\n")
            subprocess.run(["sudo", "dmsetup", "create", "bluelessmalo"], input=tabla, text=True, check=True)
            try:
                r = subprocess.run(["sudo", "env", "BLUELESS_LANG=es", BLUELESS, "image",
                                    "/dev/mapper/bluelessmalo", copia, "--reintentos", "2"],
                                   capture_output=True, text=True)
                print(r.stdout, r.stderr[-2000:])
                assert r.returncode == 5, f"salió con {r.returncode}"
                assert f"Ilegible: {CUANTOS * 512} bytes" in r.stdout, "se perdió más de lo dañado"
            finally:
                sudo("dmsetup", "remove", "--retry", "bluelessmalo")
        finally:
            sudo("losetup", "-d", bucle)
        hecho = copia.read_bytes()
        desde, hasta = MALO * 512, (MALO + CUANTOS) * 512
        esperado = datos[:desde] + bytes(hasta - desde) + datos[hasta:]
        assert hecho == esperado, "la copia no es el original con solo lo ilegible a ceros"
        mapa = Path(f"{copia}.map").read_text()
        assert f"0x{desde:X}  0x{hasta - desde:X}  -" in mapa, mapa
        print("bien")


if __name__ == "__main__":
    main()
