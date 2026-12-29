"""La unidad virtual: se busca en una imagen, se sirve la sesión y se lee por WebDAV.

Solo en la integración continua. Trabaja sobre archivos, sin sudo.
"""
import os, random, struct, subprocess, sys, tempfile, urllib.error, urllib.request, zlib
import xml.etree.ElementTree as ET
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
BLUELESS = RAIZ / "target" / "debug" / "blueless"


def png():
    def parte(tipo, datos):
        return struct.pack(">I", len(datos)) + tipo + datos + struct.pack(">I", zlib.crc32(tipo + datos))
    azar = random.Random(7)
    filas = b"".join(b"\0" + azar.randbytes(200 * 3) for _ in range(100))
    return (b"\x89PNG\r\n\x1a\n" + parte(b"IHDR", struct.pack(">IIBBBBB", 200, 100, 8, 2, 0, 0, 0))
            + parte(b"IDAT", zlib.compress(filas)) + parte(b"IEND", b""))


def pedir(url, metodo="GET", **cabeceras):
    pedido = urllib.request.Request(url, method=metodo, headers=cabeceras)
    with urllib.request.urlopen(pedido, timeout=30) as r:
        return r.status, r.read()


def archivos(base, url):
    """Todas las direcciones de archivo que cuelgan de `url`."""
    estado, cuerpo = pedir(url, "PROPFIND", Depth="1")
    assert estado == 207, estado
    for respuesta in ET.fromstring(cuerpo).findall("{DAV:}response"):
        href = base + respuesta.findtext("{DAV:}href")
        if href.rstrip("/") == url.rstrip("/"):
            continue
        if respuesta.find(".//{DAV:}collection") is None:
            yield href
        else:
            yield from archivos(base, href)


def main():
    if not os.environ.get("GITHUB_ACTIONS"):
        sys.exit("Esta prueba corre en la integración continua.")
    subprocess.run(["cargo", "build", "--quiet", "-p", "blueless-cli"], cwd=RAIZ, check=True)
    entorno = {**os.environ, "BLUELESS_LANG": "es"}
    original = png()
    with tempfile.TemporaryDirectory(prefix="blueless-unidad-") as temporal:
        imagen, sesion = Path(temporal) / "disco.img", Path(temporal) / "sesion"
        imagen.write_bytes(bytes(1 << 20) + original + bytes(3 << 20))
        r = subprocess.run([BLUELESS, "scan", imagen, "--sesion", sesion], capture_output=True, text=True,
                           env=entorno)
        print(r.stdout, r.stderr[-2000:])
        assert r.returncode == 0, r.returncode
        servidor = subprocess.Popen([BLUELESS, "unidad", sesion], stdout=subprocess.PIPE, text=True, env=entorno)
        try:
            url = servidor.stdout.readline().strip()
            assert url.startswith("http://127.0.0.1:"), url
            base = url[:url.index("/", len("http://"))]
            hallados = list(archivos(base, url))
            contenidos = [pedir(h)[1] for h in hallados]
            assert original in contenidos, f"no está el PNG entre {hallados}"
            estado, trozo = pedir(hallados[contenidos.index(original)], Range="bytes=8-15")
            assert (estado, trozo) == (206, original[8:16]), (estado, trozo)
            for malo, metodo in ((base + "/otra/", "GET"), (url, "DELETE")):
                try:
                    pedir(malo, metodo)
                    raise AssertionError(f"{metodo} {malo} no se rechazó")
                except urllib.error.HTTPError as e:
                    assert e.code in (403, 404), e.code
        finally:
            servidor.kill()
    print("bien")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
