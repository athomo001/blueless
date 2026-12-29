"""Vídeos hechos con ffmpeg, cortados antes de su índice, y reparados con otro sano.

Solo en la integración continua (Linux).
"""
import os, subprocess, sys, tempfile
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
BLUELESS = RAIZ / "target" / "debug" / "blueless"


def correr(*orden):
    r = subprocess.run([str(a) for a in orden], capture_output=True, text=True)
    assert r.returncode == 0, f"{orden}: {r.stdout[-2000:]}{r.stderr[-2000:]}"
    return r.stdout.strip()


def fotogramas(video):
    """Los que ffmpeg consigue decodificar."""
    return int(correr("ffprobe", "-v", "error", "-select_streams", "v:0", "-count_frames",
                      "-show_entries", "stream=nb_read_frames", "-of", "csv=p=0", video).split(",")[0])


def main():
    if sys.platform != "linux" or not os.environ.get("GITHUB_ACTIONS"):
        sys.exit("Esta prueba corre en la integración continua (Linux).")
    subprocess.run(["cargo", "build", "--quiet", "-p", "blueless-cli"], cwd=RAIZ, check=True)
    fallos = []
    with tempfile.TemporaryDirectory(prefix="blueless-video-") as temporal:
        trabajo = Path(temporal)
        for codec in ("libx264", "libx265"):
            sano, completo, roto, hecho = (trabajo / f"{codec}-{n}.mp4" for n in ("sano", "completo", "roto", "hecho"))
            for destino, fuente in ((sano, "testsrc2"), (completo, "testsrc")):
                correr("ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"{fuente}=size=640x360:rate=30:duration=4",
                       "-f", "lavfi", "-i", "sine=duration=4", "-c:v", codec, "-bf", "0", "-g", "30",
                       "-pix_fmt", "yuv420p", "-c:a", "aac", destino)
            datos = completo.read_bytes()
            corte = datos.rindex(b"moov") - 4
            roto.write_bytes(datos[:corte * 3 // 4])
            try:
                print(correr(BLUELESS, "reparar", roto, sano, hecho))
                n = fotogramas(hecho)
                print(f"{codec}: {n} de 120 fotogramas (se cortó un cuarto)")
                assert n >= 60, f"solo {n}"
            except AssertionError as e:
                fallos.append(f"{codec}: {e}")
    print("\n".join(fallos) or "bien")
    sys.exit(1 if fallos else 0)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
