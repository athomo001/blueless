"""Prueba contra la imagen pública "NTFS Undelete Test #1" de Brian Carrier (GPL, no se incluye).
https://dftt.sourceforge.net/test7/index.html

Uso: python pruebas/dftt_ntfs.py   (descarga a una carpeta temporal y compila con cargo)
"""
import hashlib
import subprocess
import sys
import tempfile
import urllib.request
import zipfile
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8")

URL = "https://prdownloads.sourceforge.net/dftt/7-undel-ntfs.zip?download"
MD5_IMAGEN = "e7dbb96759d9cd62b729463ebfe61dab"
ESPERADOS = {  # nombre en el informe oficial: (tamaño, md5)
    "res1.dat": (101, "9036637712b491904cd0bfbdbe648453"),
    "sing1.dat": (780, "59b20779f69ff9f0ac5fcd2c38835a79"),
    "mult1.dat": (3801, "ffd27bd782bdce67750b6b9ee069d2ef"),
    "mult1.dat ADS": (1234, "ba1b9eedb1c091ddca253d35dde8f616"),
    "frag1.dat": (1584, "7a3bc5b763bef201202108f4ba128149"),
    "frag2.dat": (3873, "0e80ab84ef0087e60dfc67b88a1cf13e"),
    "mult2.dat": (1715, "59cf0e9cd107bc1e75afb7374f6e05bb"),
    "frag3.dat": (2027, "21121699487f3fbbdb9a4b3391b6d3e0"),
    "sing2.dat": (1005, "c229626f6a71b167ad7e50c4f2fccdb1"),
}


def md5(path):
    return hashlib.md5(path.read_bytes()).hexdigest()


with tempfile.TemporaryDirectory() as tmp:
    tmp = Path(tmp)
    zip_path = tmp / "img.zip"
    urllib.request.urlretrieve(URL, zip_path)
    imagen = tmp / "ntfs.dd"
    with zipfile.ZipFile(zip_path) as z:
        imagen.write_bytes(z.read("7-undel-ntfs/7-ntfs-undel.dd"))
    assert md5(imagen) == MD5_IMAGEN, "la imagen descargada no es la publicada"

    salida = tmp / "salida"
    raiz = Path(__file__).resolve().parent.parent
    subprocess.run(["cargo", "run", "-q", "--release", "-p", "blueless-cli", "--", "recover", str(imagen), str(salida)],
                   cwd=raiz, check=True)

    recuperados = {md5(p): p for p in salida.rglob("*") if p.is_file()}
    fallos = 0
    for nombre, (tamano, huella) in ESPERADOS.items():
        ruta = recuperados.get(huella)
        ok = ruta is not None and ruta.stat().st_size == tamano
        fallos += not ok
        print(f"{'OK ' if ok else 'FALLA'} {nombre:14} {ruta.relative_to(salida) if ruta else ''}")
    assert md5(imagen) == MD5_IMAGEN, "la imagen de origen cambió"
    print(f"{len(ESPERADOS) - fallos}/{len(ESPERADOS)} idénticos al original; origen sin cambios")
    sys.exit(1 if fallos else 0)
