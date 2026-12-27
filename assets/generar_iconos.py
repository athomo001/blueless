"""Genera logo transparente e iconos desde la mascota original. Uso: python assets/generar_iconos.py"""
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter

RAIZ = Path(__file__).resolve().parent.parent
ORIGEN = RAIZ / "assets" / "logo" / "original.png"
SALIDA = RAIZ / "assets" / "logo"


def recortar_fondo(img):
    """Quita el gris y las líneas de movimiento: queda solo la figura conectada al vientre."""
    fondo = Image.new("RGB", img.size, img.getpixel((5, 5)))
    r, g, b = ImageChops.difference(img, fondo).split()
    dif = ImageChops.lighter(ImageChops.lighter(r, g), b)
    mascara = dif.point(lambda v: 255 if v > 34 else 0)
    # Rellenar huecos grises interiores (lente, sombras): solo es fondo lo que toca el borde.
    exterior = mascara.copy()
    ImageDraw.floodfill(exterior, (0, 0), 128)
    llena = exterior.point(lambda v: 0 if v == 128 else 255)
    ImageDraw.floodfill(llena, (img.width // 2, int(img.height * 0.75)), 128)
    figura = llena.point(lambda v: 255 if v == 128 else 0)
    alfa = figura.filter(ImageFilter.MinFilter(3)).filter(ImageFilter.GaussianBlur(1))
    rgba = img.convert("RGBA")
    rgba.putalpha(alfa)
    figura = rgba.crop(alfa.getbbox())
    # Restos de líneas pegadas a la aleta: borrado a mano, válido solo para este original.
    canal = figura.getchannel("A")
    puntos = [(0, 870), (232, 870), (240, 970), (162, 1041), (94, 1127), (75, 1214), (61, 1310), (0, 1310)]
    ImageDraw.Draw(canal).polygon(puntos, fill=0)
    figura.putalpha(canal)
    return figura


def cuadrado(img, lado, margen=0.04):
    util = int(lado * (1 - 2 * margen))
    copia = img.copy()
    copia.thumbnail((util, util), Image.LANCZOS)
    lienzo = Image.new("RGBA", (lado, lado), (0, 0, 0, 0))
    lienzo.paste(copia, ((lado - copia.width) // 2, (lado - copia.height) // 2), copia)
    return lienzo


def icono_cara(img):
    """Para 16-48 px: cabeza y lupa sobre círculo azul; el cuerpo entero no se lee."""
    w, h = img.size
    cara = img.crop((int(w * 0.13), int(h * 0.09), int(w * 0.80), int(h * 0.56)))
    base = Image.new("RGBA", (1024, 1024), (0, 0, 0, 0))
    ImageDraw.Draw(base).ellipse((0, 0, 1023, 1023), fill=(5, 82, 255, 255))
    base.alpha_composite(cuadrado(cara, 1024, 0.0))
    recorte = Image.new("L", (1024, 1024), 0)
    ImageDraw.Draw(recorte).ellipse((0, 0, 1023, 1023), fill=255)
    base.putalpha(ImageChops.multiply(base.getchannel("A"), recorte))
    return base


if __name__ == "__main__":
    SALIDA.mkdir(parents=True, exist_ok=True)
    figura = recortar_fondo(Image.open(ORIGEN).convert("RGB"))
    cuadrado(figura, 1024).save(SALIDA / "blueless-logo.png")
    cara = icono_cara(figura)
    iconos = []
    for lado in (16, 24, 32, 48, 64, 128, 256, 512):
        fuente = cara if lado <= 48 else cuadrado(figura, 1024)
        icono = fuente.resize((lado, lado), Image.LANCZOS)
        icono.save(SALIDA / f"icono-{lado}.png")
        if lado <= 256:
            iconos.append(icono)
    iconos[-1].save(SALIDA / "blueless.ico", sizes=[i.size for i in iconos], append_images=iconos[:-1])
    assert Image.open(SALIDA / "blueless-logo.png").getpixel((2, 2))[3] == 0, "el fondo no quedó transparente"
    assert len(Image.open(SALIDA / "blueless.ico").info["sizes"]) == len(iconos), "faltan tamaños en el .ico"
    print("listo:", SALIDA)
