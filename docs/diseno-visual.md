# Diseño visual

## Mascota y logo

Pingüino detective con lupa y franja azul. Original: `assets/logo/original.png` (generado con Gemini; revisar sus términos antes de publicar o registrar la marca).

| Archivo en `assets/logo/` | Uso |
|---|---|
| `blueless-logo.png` | Logo con fondo transparente, 1024 px |
| `icono-16/24/32/48.png` | Cara y lupa sobre círculo azul |
| `icono-64/128/256/512.png` | Cuerpo entero |
| `blueless.ico` | Icono de Windows (16 a 256) |

Se regeneran con `python assets/generar_iconos.py`. El borrado de las líneas junto a la aleta está ajustado a mano a este original.

## Colores

| Nombre | Hex | Uso |
|---|---|---|
| Fondo | `#10151F` | Ventana |
| Panel | `#1A2130` | Tarjetas, mapa |
| Texto | `#EEF2F8` | Principal |
| Texto suave | `#9AA7BD` | Secundario |
| Azul Blueless | `#0552FF` | Acción principal, franja |
| Cian | `#1CCBFA` | Encontrado |
| Ámbar | `#F5A63C` | Advertencia, sector dañado |

Tema oscuro primero; el claro queda pendiente. Fuente: la del sistema (Segoe UI).

## Estados de archivo (icono + texto, nunca solo color)

| Estado | Icono | Color |
|---|---|---|
| Verificado | ✔ en círculo | Verde `#3CCB7F` |
| Probable | ? en círculo | Cian |
| Parcial | medio círculo | Ámbar |
| Sobrescrito | ✖ | Rojo `#F06060` |
| Sin datos | círculo vacío | Gris `#7C879C` |
| Cifrado | candado | Violeta `#A58BFA` |

## Pantallas

1. **Inicio:** logo, lista de discos como tarjetas, "Abrir imagen".
2. **Objetivo:** tres opciones grandes y destino.
3. **Diagnóstico:** semáforo con texto llano.
4. **Escaneo:** franja del pingüino arriba, resultados debajo y ocupando la mayor parte.
5. **Recuperación y reporte.**

Vacíos y errores: pingüino quieto con una frase y una acción.

## Animación

Prototipo: abrir `assets/animacion/pinguino.html` en un navegador (`?t=5` adelanta 5 segundos). La animación actual está en `crates/gui/src/penguin.rs`; este prototipo quedó atrás.

**Cómo está hecho.** El personaje es un dibujo vectorial por piezas (torso, cabeza, ojo, pico, aletas, patas, lupa), cada una girando en su articulación. No se deforma ninguna imagen. Es una versión simplificada de la mascota, de perfil.

**Reglas de movimiento natural:**
- La pata apoyada no patina: retrocede respecto al cuerpo a la misma velocidad con que este avanza.
- Las patas van desfasadas medio ciclo, con 60 % del tiempo en el suelo.
- El cuerpo se balancea hacia la pata de apoyo; la cabeza compensa.
- Las aletas acompañan con un pequeño retraso.
- Parpadea y respira cuando está quieto.

| Momento | El pingüino | Disparador real en la app |
|---|---|---|
| Buscando | Camina | Escaneo en curso |
| Revisando | Se agacha con la lupa | Analizando una zona con candidatos |
| Encontrado | Salta y sale un archivo | Hallazgo nuevo |
| Zona vacía | Sigue camino | Región a ceros |
| Sector dañado | Levanta la ceja | Error de lectura |
| Terminado | Celebra | Fin del escaneo |

**Honestidad:** en la app el pingüino reacciona a eventos reales del motor y el mapa refleja sectores reales. En el prototipo todo es simulado.

**Accesibilidad y rendimiento:** con "reducir movimiento" del sistema, el personaje queda quieto; botón de pausa; el estado siempre está en texto. La animación nunca frena el escaneo y se detiene con la ventana minimizada.

**Paso a la app (`egui`):** dibujar cada pieza como forma o textura y aplicar las mismas transformaciones; el código de tiempos se porta tal cual. **[propuesta, sin probar]**

## Pendiente

- Acercar el dibujo animado al detalle de la mascota, idealmente con un ilustrador sobre este mismo esqueleto.
- Ojo gigante visto a través de la lupa al inspeccionar, como en el logo.
- Vista de frente para pantallas de bienvenida y error.
- Tema claro e iconos de tipos de archivo.
