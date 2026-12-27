"""Dibuja los mapas mentales en SVG. Uso: python docs/mapas/generar.py"""
from pathlib import Path
from xml.dom import minidom
from xml.sax.saxutils import escape

AQUI = Path(__file__).resolve().parent
COLORES = ["#0552ff", "#1ccbfa", "#3ccb7f", "#f5a63c", "#a58bfa", "#f06060"]
FILA = 30

MAPAS = {
    "producto": ("Blueless", {
        "Escenarios": ["Borrado y papelera", "Formato rápido", "Reinstalación", "Unidad RAW", "Partición perdida", "Disco dañado"],
        "Sistemas": ["NTFS", "exFAT y FAT", "ext4 (0.3)", "XFS, Btrfs, RAID (0.4)", "APFS, ReFS, ZFS (1.x)"],
        "Entrega": ["Otro disco", "Unidad virtual", "Reconstruir en el sitio", "Mismo disco (con riesgo)"],
        "Confianza": ["Estado con motivo", "Validación de contenido", "Informe forense", "Banco de pruebas público"],
        "No se puede": ["Sobrescrito", "TRIM ejecutado", "Cifrado sin clave", "Mac T2 fuera del equipo", "Fallo físico"],
    }),
    "motor": ("Motor", {
        "Leer (io)": ["Imagen y disco", "Solo lectura", "Estado por rango", "Mapa reanudable"],
        "Ubicar": ["MBR y GPT", "Geometría por hipótesis", "Generaciones"],
        "Evidencia": ["Árbol vivo", "Restos borrados", "Journal e índices", "Shadow copies", "Carving"],
        "Decidir": ["Validadores incrementales", "Un cluster, un archivo", "Fusión de testigos"],
        "Entregar": ["Sesión SQLite", "Exportar con hashes", "CLI y GUI"],
    }),
    "hoja-de-ruta": ("Ruta", {
        "Ahora": ["P0 verificar investigación", "P1 experimentos"],
        "Motor": ["F1 base", "F2 NTFS borrados", "F3 NTFS formateado", "F4 exFAT y FAT"],
        "Producto": ["F5 discos reales", "F6 validación y carving", "F7 interfaz", "F8 publicar 0.1"],
        "Después": ["0.2 fragmentos y discos dañados", "0.3 ext4 e in situ", "0.4 LVM, RAID, XFS, Btrfs", "1.x APFS, ReFS, ZFS"],
    }),
}


def curva(x1, y1, x2, y2, color, grosor):
    m = (x1 + x2) / 2
    return f'<path d="M{x1} {y1}C{m} {y1} {m} {y2} {x2} {y2}" fill="none" stroke="{color}" stroke-width="{grosor}"/>'


def caja(x, y, texto, ancho, fondo, borde, negrita=False):
    peso = ' font-weight="bold"' if negrita else ""
    return (f'<rect x="{x}" y="{y - 12}" width="{ancho}" height="24" rx="12" fill="{fondo}" stroke="{borde}"/>'
            f'<text x="{x + ancho / 2}" y="{y + 5}" text-anchor="middle"{peso}>{escape(texto)}</text>')


def dibujar(titulo, ramas):
    alto = (sum(len(h) for h in ramas.values()) + len(ramas)) * FILA + 30
    partes, y, centro = [], 30, alto / 2
    for i, (rama, hojas) in enumerate(ramas.items()):
        color = COLORES[i % len(COLORES)]
        medio = y + (len(hojas) - 1) * FILA / 2
        partes.append(curva(150, centro, 210, medio, color, 3))
        partes.append(caja(210, medio, rama, 160, "#1a2130", color, True))
        for hoja in hojas:
            partes.append(curva(370, medio, 430, y, color, 1.5))
            partes.append(caja(430, y, hoja, 260, "#10151f", color))
            y += FILA
        y += FILA
    partes.append(caja(20, centro, titulo, 130, "#0552ff", "#1ccbfa", True))
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 710 {alto}" width="710" height="{alto}" '
            f'font-family="Segoe UI, sans-serif" font-size="13" fill="#eef2f8">'
            f'<rect width="710" height="{alto}" fill="#10151f"/>{"".join(partes)}</svg>')


if __name__ == "__main__":
    for nombre, (titulo, ramas) in MAPAS.items():
        svg = dibujar(titulo, ramas)
        minidom.parseString(svg)  # falla si el SVG no es XML válido
        (AQUI / f"{nombre}.svg").write_text(svg, encoding="utf-8")
        print(nombre + ".svg")
