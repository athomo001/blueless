"""Imágenes «Deleted File Recovery» de NIST CFReDS: qué entrega Blueless en cada una.

Solo mide: la lista de lo que debería salir está en un PDF de NIST
(dfr-images/setup-july-10-2012.pdf), así que la comparación todavía es a mano.
Corre en la integración continua.
"""
import bz2, collections, os, subprocess, sys, tempfile, urllib.request
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
BASE = "https://cfreds-archive.nist.gov/dfr-images/"
CASOS = ["01", "01-recycle", "02", "03", "04", "05", "05-braid", "05-nest", "06", "07", "07-one",
         "07-two", "08", "09", "10", "11", "11-mft", "11-compress", "12", "13", "14", "15", "16", "17"]
SISTEMAS = ["fat", "xfat", "ntfs", "ext", "osx"]


def main():
    if not os.environ.get("GITHUB_ACTIONS"):
        sys.exit("Esta prueba corre en la integración continua.")
    subprocess.run(["cargo", "build", "--quiet", "--release", "-p", "blueless-cli"], cwd=RAIZ, check=True)
    exe = RAIZ / "target" / "release" / "blueless"
    filas = ["| Imagen | Entregados | Sin marca | Salida |", "|---|---|---|---|"]
    for nombre in (f"dfr-{caso}-{sistema}" for caso in CASOS for sistema in SISTEMAS):
        with tempfile.TemporaryDirectory(prefix="blueless-nist-") as temporal:
            imagen, salida = Path(temporal) / "imagen.dd", Path(temporal) / "salida"
            try:
                # NIST responde 403 al identificador por defecto de Python.
                pedido = urllib.request.Request(f"{BASE}{nombre}.dd.bz2", headers={"User-Agent": "generic-client"})
                with urllib.request.urlopen(pedido, timeout=60) as r:
                    imagen.write_bytes(bz2.decompress(r.read()))
            except (OSError, ValueError) as e:  # no todas las combinaciones existen
                print(f"== {nombre}: no disponible ({e})")
                continue
            try:
                r = subprocess.run([exe, "recover", imagen, salida, "--rapido"], capture_output=True,
                                   text=True, encoding="utf-8", errors="replace", timeout=300)
                codigo = r.returncode
            except subprocess.TimeoutExpired:
                codigo = "sin terminar"
            hallados = sorted(p for p in salida.rglob("*")
                              if p.is_file() and not p.name.startswith("blueless-"))
            marcas = collections.Counter(p.suffix for p in hallados)
            sin = len(hallados) - sum(marcas[m] for m in (".dañado", ".dudoso", ".parcial", ".incompleto"))
            print(f"== {nombre}")
            for p in hallados:
                print(f"  {p.stat().st_size:>10}  {p.relative_to(salida).as_posix()}")
            filas.append(f"| {nombre} | {len(hallados)} | {sin} | {codigo} |")
    tabla = "\n".join(filas)
    print(tabla)
    if resumen := os.environ.get("GITHUB_STEP_SUMMARY"):
        Path(resumen).write_text(f"## NIST\n\n{tabla}\n", encoding="utf-8")
    if len(filas) == 2:
        sys.exit("No se descargó ninguna imagen: no se midió nada.")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
