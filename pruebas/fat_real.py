"""Crea volúmenes FAT y exFAT con los controladores de Linux (WSL), borra archivos
y comprueba que todo lo que Blueless entrega sin marca es idéntico al original.

Solo Linux, con sudo: pensada para la integración continua (una máquina desechable).
Trabaja con imágenes en una carpeta temporal; no toca ningún disco.
"""
import os, shutil, subprocess, sys, tempfile
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent

DENTRO = r'''
import hashlib, io, json, os, random, shutil, struct, subprocess, sys, zipfile, zlib
work, tools = sys.argv[1], sys.argv[2]
random.seed(1)
rnd = lambda n: random.randbytes(n)

def docx(n):
    b = io.BytesIO()
    with zipfile.ZipFile(b, "w") as z:
        z.writestr("[Content_Types].xml", "<Types/>")
        z.writestr("word/document.xml", rnd(n))
    return b.getvalue()

def mp3(frames):
    return b"".join(b"\xff\xfb\x90\x00" + rnd(413).replace(b"\xff", b"\x00") for _ in range(frames))

def png(n):
    def chunk(k, d): return struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IDAT", rnd(n)) + chunk(b"IEND", b"")

def mkfs(kind, img, change=None):
    name, pkg = ("mkfs.exfat", "exfatprogs") if kind == "exfat" else ("mkfs.vfat", "dosfstools")
    exe = shutil.which(name)
    if not exe:
        root = f"{tools}/{pkg}"
        if not os.path.isdir(root):
            os.makedirs(tools, exist_ok=True)
            subprocess.run(["apt-get", "download", pkg], cwd=tools, check=True, capture_output=True)
            deb = next(f for f in os.listdir(tools) if f.startswith(pkg + "_"))
            subprocess.run(["dpkg", "-x", f"{tools}/{deb}", root], check=True)
        exe = next(f"{d}/{name}" for d, _, files in os.walk(root) if name in files)
    args = {"fat12": ["-F", "12", "-s", "8"], "fat16": ["-F", "16", "-s", "4"],
            "fat32": ["-F", "32", "-s", "1"], "exfat": ["-c", "4K"]}[kind]
    if change:  # duplica los sectores por cluster
        at = args.index("-s") + 1
        args[at] = str(int(args[at]) * 2)
    subprocess.run([exe, *args, img], check=True, capture_output=True)

manifest = {}
for kind, mb in [("fat12", 8), ("fat16", 64), ("fat32", 128), ("exfat", 64)]:
    img, mnt = f"/tmp/blueless-{kind}.img", f"/tmp/blueless-mnt-{kind}"
    with open(img, "wb") as f:
        f.truncate(mb << 20)
    mkfs(kind, img)
    os.makedirs(mnt, exist_ok=True)
    subprocess.run(["mount", "-o", "loop", img, mnt], check=True)
    files = {}
    def put(name, data):
        path = f"{mnt}/{name}"
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as f:
            f.write(data); f.flush(); os.fsync(f.fileno())
        files[name] = data
    def interleave(a, x, b, y, step=4096):
        """Escribe dos archivos a trozos: quedan fragmentados y entrelazados."""
        with open(f"{mnt}/{a}", "wb") as fa, open(f"{mnt}/{b}", "wb") as fb:
            for i in range(0, max(len(x), len(y)), step):
                for f, d in ((fa, x), (fb, y)):
                    f.write(d[i:i + step]); f.flush(); os.fsync(f.fileno())
        files[a], files[b] = x, y
    try:
        put("informe.docx", docx(30000))
        put("foto con nombre largo.png", png(20000))
        put("cancion.mp3", mp3(80))
        put("musica/disco/tema.mp3", mp3(50))
        put("musica/disco/carta.docx", docx(9000))
        put("vacio.txt", b"")
        put("se_queda.bin", rnd(12000))
        interleave("mezclado.docx", docx(40000), "mezclado.mp3", mp3(100))
        interleave("uno.mp3", mp3(90), "dos.mp3", mp3(90))
        # Partido en dos: medio documento, un estorbo y el resto.
        doc = docx(60000)
        with open(f"{mnt}/partido.docx", "wb") as f:
            f.write(doc[:16384]); f.flush(); os.fsync(f.fileno())
            put("musica/estorbo.bin", rnd(24576))
            f.write(doc[16384:]); f.flush(); os.fsync(f.fileno())
        files["partido.docx"] = doc
        os.sync()
        for name in list(files):
            if name != "se_queda.bin":
                os.remove(f"{mnt}/{name}")
        os.rmdir(f"{mnt}/musica/disco"); os.rmdir(f"{mnt}/musica")
        del files["se_queda.bin"], files["musica/estorbo.bin"]
    finally:
        subprocess.run(["umount", mnt], check=True)
        os.rmdir(mnt)
    shutil.copy(img, f"{work}/{kind}.img")
    manifest[kind] = {n: hashlib.sha256(d).hexdigest() for n, d in files.items()}

    # Formato rápido encima: mismos parámetros y, en FAT, otro tamaño de cluster.
    variants = [("formateado", None)]
    if kind in ("fat16", "fat32"):
        variants.append(("otro-cluster", "-s"))
    for label, change in variants:
        shutil.copy(f"{work}/{kind}.img", img)
        mkfs(kind, img, change)
        shutil.copy(img, f"{work}/{kind}-{label}.img")
        manifest[f"{kind}-{label}"] = manifest[kind]
    os.remove(img)
json.dump(manifest, open(f"{work}/manifest.json", "w"))
'''


def main():
    if sys.platform != "linux":
        sys.exit("Esta prueba corre en la integración continua (Linux).")
    import hashlib, json
    work = Path(tempfile.mkdtemp(prefix="blueless-fat-"))
    (work / "dentro.py").write_text(DENTRO, encoding="utf-8")
    subprocess.run(["sudo", "python3", work / "dentro.py", work, work / "herramientas"], check=True)
    subprocess.run(["cargo", "build", "--quiet"], cwd=RAIZ, check=True)
    exe = RAIZ / "target" / "debug" / "blueless"
    manifest = json.loads((work / "manifest.json").read_text())
    digest = lambda p: hashlib.sha256(p.read_bytes()).hexdigest()
    wrong = 0
    for kind, files in manifest.items():
        img, out = work / f"{kind}.img", work / kind
        before = digest(img)
        run = subprocess.run([exe, "recover", img, out], capture_output=True, text=True, encoding="utf-8")
        assert run.returncode in (0, 5), run.stderr
        assert digest(img) == before, "¡el origen cambió!"
        got = {p.relative_to(out).as_posix(): p for p in out.rglob("*")
               if p.is_file() and not p.name.startswith("blueless-")}
        marks = (".dañado", ".dudoso", ".parcial", ".incompleto")
        originals = set(files.values()) | {hashlib.sha256(b"").hexdigest()}
        bad = [n for n, p in got.items() if not n.endswith(marks) and digest(p) not in originals
               and not n.endswith("estorbo.bin")]
        wrong += len(bad)
        good = {digest(p) for n, p in got.items() if not n.endswith(marks)}
        ok = [n for n, sha in files.items() if sha in good]
        rebuilt = run.stdout.count("rearmado")
        print(f"{kind:<20} íntegros {len(ok):>2}/{len(files)}  rearmados {rebuilt}  marcados "
              f"{sum(n.endswith(marks) for n in got):>2}  FALSOS BUENOS {len(bad)} {bad or ''}")
        print("    faltan:", ", ".join(n for n in files if n not in ok) or "ninguno")
    shutil.rmtree(work)
    print(f"\n{wrong} archivos malos entregados como buenos")
    sys.exit(1 if wrong else 0)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
