//! La mascota: un pingüino de Humboldt de dibujo animado sobre la tira de
//! sectores. Cada acción solo dice a qué `Pose` quiere llegar; unos resortes la
//! persiguen (de ahí la inercia) y `draw` la pinta como una sola silueta.

use std::f32::consts::{PI, TAU};

use resvg::{tiny_skia, usvg};

pub const WIDTH: u32 = 640;
pub const HEIGHT: u32 = 216;
const FLOOR: f32 = 188.0;
const CELLS: usize = 21;
const SUPPORT: f32 = 0.6; // fracción del paso en el suelo
const STEP: f32 = 24.0;
const CYCLE: f32 = 0.66;
const SPEED: f32 = STEP / (SUPPORT * CYCLE); // así la pata apoyada no patina

#[derive(Clone, Copy, PartialEq)]
pub enum Mood {
    Idle,
    /// Trabajando: encadena acciones.
    Walk,
    Found,
    Damaged,
    Done,
    /// En pausa.
    Sleep,
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Stand,
    Walk,
    Search,
    Slide,
    Dive,
    Shake,
    Scratch,
    Flap,
    Preen,
    Yawn,
    Cheer,
    Worry,
    Dance,
    Sleep,
}

/// Lo que hace mientras busca, en orden, con su duración.
const WORK: [(Act, f32); 12] = [
    (Act::Walk, 3.2),
    (Act::Search, 2.8),
    (Act::Walk, 2.0),
    (Act::Slide, 2.4),
    (Act::Shake, 1.2),
    (Act::Walk, 2.4),
    (Act::Dive, 2.6),
    (Act::Walk, 2.0),
    (Act::Scratch, 2.0),
    (Act::Walk, 2.2),
    (Act::Flap, 1.6),
    (Act::Preen, 2.2),
];

/// Cuando no hay nada que hacer.
const REST: [(Act, f32); 8] = [
    (Act::Stand, 3.0),
    (Act::Preen, 2.4),
    (Act::Stand, 2.0),
    (Act::Flap, 1.6),
    (Act::Stand, 2.5),
    (Act::Yawn, 2.2),
    (Act::Scratch, 2.0),
    (Act::Shake, 1.2),
];

#[derive(Clone, Copy, PartialEq)]
enum Eyes {
    Open,
    Closed,
    /// ^ ^
    Happy,
    Wide,
    Worried,
}

struct Foot {
    x: f32,
    lift: f32,
    turn: f32,
}

struct Pose {
    /// Curvatura de la columna, en grados y hacia delante: cadera, pecho,
    /// cuello y cabeza. Cada tramo se suma al anterior.
    lean: f32,
    chest: f32,
    neck: f32,
    head: f32,
    stretch: f32,
    near_wing: f32,
    far_wing: f32,
    /// Giro de todo el cuerpo, para deslizarse de panza.
    roll: f32,
    /// Bajada del cuerpo (positivo) y salto (negativo).
    drop: f32,
    jump: f32,
    near_foot: Foot,
    far_foot: Foot,
    eyes: Eyes,
    beak: f32,
    glass: bool,
}

/// Cuántos valores de la pose llevan inercia.
const SPRUNG: usize = 8;

impl Pose {
    fn sprung(&self) -> [f32; SPRUNG] {
        [
            self.lean,
            self.chest,
            self.neck,
            self.head,
            self.stretch,
            self.near_wing,
            self.far_wing,
            self.roll,
        ]
    }

    fn set_sprung(&mut self, v: [f32; SPRUNG]) {
        [
            self.lean,
            self.chest,
            self.neck,
            self.head,
            self.stretch,
            self.near_wing,
            self.far_wing,
            self.roll,
        ] = v;
    }
}

/// Rigidez y freno de cada resorte: la cabeza va más suelta que la cadera.
const SPRINGS: [(f32, f32); SPRUNG] = [
    (260.0, 24.0),
    (180.0, 18.0),
    (150.0, 16.0),
    (130.0, 14.0),
    (300.0, 22.0),
    (420.0, 26.0),
    (420.0, 26.0),
    (90.0, 15.0),
];

impl Default for Pose {
    fn default() -> Self {
        let foot = |x| Foot {
            x,
            lift: 0.0,
            turn: 0.0,
        };
        Self {
            lean: 0.0,
            chest: 2.0,
            neck: 2.0,
            head: 0.0,
            stretch: 1.0,
            near_wing: 14.0,
            far_wing: -10.0,
            roll: 0.0,
            drop: 0.0,
            jump: 0.0,
            near_foot: foot(8.0),
            far_foot: foot(-12.0),
            eyes: Eyes::Open,
            beak: 0.0,
            glass: false,
        }
    }
}

/// Curva suave de 0 a 1.
fn smooth(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

pub struct Penguin {
    x: f32,
    dir: f32,
    phase: f32,
    time: f32,
    in_mood: f32,
    /// Posición en la lista de acciones y tiempo dentro de la actual.
    step: usize,
    in_act: f32,
    /// Valor y velocidad de cada resorte.
    body: [f32; SPRUNG],
    speed: [f32; SPRUNG],
    pub mood: Mood,
}

impl Default for Penguin {
    fn default() -> Self {
        Self {
            x: 90.0,
            dir: 1.0,
            phase: 0.0,
            time: 0.0,
            in_mood: 0.0,
            step: 0,
            in_act: 0.0,
            body: Pose::default().sprung(),
            speed: [0.0; SPRUNG],
            mood: Mood::Idle,
        }
    }
}

impl Penguin {
    pub fn set(&mut self, mood: Mood) {
        // Una reacción se ve entera antes de la siguiente.
        let busy = matches!(self.mood, Mood::Found | Mood::Damaged) && self.in_mood < 1.4;
        if self.mood != mood && (!busy || matches!(mood, Mood::Done | Mood::Sleep)) {
            self.set_now(mood);
        }
    }

    fn set_now(&mut self, mood: Mood) {
        self.mood = mood;
        self.in_mood = 0.0;
        self.in_act = 0.0;
    }

    fn list(&self) -> &'static [(Act, f32)] {
        if self.mood == Mood::Idle {
            &REST
        } else {
            &WORK
        }
    }

    fn act(&self) -> (Act, f32) {
        match self.mood {
            Mood::Found => (Act::Cheer, 1.6),
            Mood::Damaged => (Act::Worry, 1.6),
            Mood::Done => (Act::Dance, 5.0),
            Mood::Sleep => (Act::Sleep, f32::MAX),
            Mood::Idle | Mood::Walk => {
                let list = self.list();
                list[self.step % list.len()]
            }
        }
    }

    pub fn advance(&mut self, dt: f32, scanning: bool) {
        self.time += dt;
        self.in_mood += dt;
        self.in_act += dt;
        let (act, lasts) = self.act();
        let speed = match act {
            Act::Walk => {
                self.phase = (self.phase + dt / CYCLE) % 1.0;
                SPEED
            }
            // Arranca, se lanza y frena.
            Act::Slide => 170.0 * (PI * (self.in_act / lasts).min(1.0)).sin(),
            _ => 0.0,
        };
        self.x += self.dir * speed * dt;
        if (self.x > WIDTH as f32 - 90.0 && self.dir > 0.0) || (self.x < 90.0 && self.dir < 0.0) {
            self.dir = -self.dir;
        }
        match self.mood {
            Mood::Found | Mood::Damaged if self.in_mood > lasts => {
                self.set_now(if scanning { Mood::Walk } else { Mood::Idle });
            }
            Mood::Done if self.in_mood > lasts => self.set_now(Mood::Idle),
            Mood::Idle | Mood::Walk if self.in_act > lasts => {
                self.step = (self.step + 1) % self.list().len();
                self.in_act = 0.0;
            }
            _ => {}
        }
        // Pasos cortos: con saltos largos los resortes se disparan.
        let target = self.target().sprung();
        let steps = (dt * 120.0).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as usize {
            for i in 0..SPRUNG {
                let (stiff, brake) = SPRINGS[i];
                self.speed[i] += ((target[i] - self.body[i]) * stiff - self.speed[i] * brake) * h;
                self.body[i] += self.speed[i] * h;
            }
        }
    }

    /// La pose que se ve: la buscada, con la inercia de los resortes.
    fn pose(&self) -> Pose {
        let mut p = self.target();
        p.set_sprung(self.body);
        p
    }

    fn target(&self) -> Pose {
        let (act, lasts) = self.act();
        let (t, a) = (self.time, self.in_act);
        // Entra y sale de la postura sin saltos.
        let k = smooth(a / 0.35) * smooth((lasts - a) / 0.35);
        let mut p = Pose {
            stretch: 1.0 + (t * 2.6).sin() * 0.012,
            ..Pose::default()
        };
        if t % 3.4 < 0.14 {
            p.eyes = Eyes::Closed;
        }
        match act {
            Act::Stand => {
                p.head = (t * 0.9).sin() * 9.0;
                p.neck = (t * 0.6).sin() * 5.0;
                p.far_wing += (t * 2.6).sin() * 3.0;
                p.near_wing += (t * 2.6).sin() * 3.0;
            }
            Act::Walk => {
                let w = self.phase * TAU;
                // La cadera manda y lo de arriba llega tarde.
                p.lean = 4.0 + 6.0 * w.sin();
                p.chest = 2.0 - 7.0 * (w - 0.7).sin();
                p.neck = 3.0 + 4.0 * (w - 1.3).sin();
                p.head = -5.0 - 4.0 * (w - 1.9).sin();
                p.drop = -4.0 * w.cos().abs();
                p.stretch = 1.0 + 0.035 * (2.0 * w).cos();
                p.near_wing = 24.0 + 20.0 * (w - 0.6).sin();
                p.far_wing = -24.0 + 20.0 * (w - 0.6).sin();
                let foot = |phase: f32, base: f32| {
                    if phase < SUPPORT {
                        Foot {
                            x: base + STEP / 2.0 - STEP * phase / SUPPORT,
                            lift: 0.0,
                            turn: 0.0,
                        }
                    } else {
                        let u = (phase - SUPPORT) / (1.0 - SUPPORT);
                        Foot {
                            x: base - STEP / 2.0 + STEP * u,
                            lift: 8.0 * (PI * u).sin(),
                            turn: 24.0 * (TAU * u).sin(),
                        }
                    }
                };
                p.near_foot = foot(self.phase, 6.0);
                p.far_foot = foot((self.phase + 0.5) % 1.0, -10.0);
            }
            Act::Search => {
                let look = (a * 2.2).sin();
                p.glass = true;
                p.lean = 6.0 * k;
                p.chest = 10.0 * k + 4.0 * k * look;
                p.neck = 12.0 * k + 6.0 * k * look;
                p.head = 6.0 * k + 10.0 * k * (a * 2.2 - 0.8).sin();
                p.near_wing = 14.0 - 84.0 * k + 6.0 * k * (a * 4.0).sin();
                p.far_wing = -10.0 + 40.0 * k;
                p.eyes = Eyes::Wide;
            }
            Act::Slide => {
                // De panza, como hacen de verdad.
                p.roll = 80.0 * k;
                p.drop = 12.0 * k;
                p.neck = -26.0 * k;
                p.head = -30.0 * k;
                p.near_wing = 14.0 + 46.0 * k + 18.0 * k * (a * 16.0).sin();
                p.far_wing = -10.0 + 50.0 * k;
                p.near_foot.turn = 30.0 * k * (a * 18.0).sin();
                p.far_foot.turn = -30.0 * k * (a * 18.0).sin();
                p.eyes = Eyes::Happy;
                p.beak = 16.0 * k;
            }
            Act::Dive => {
                // Se dobla a mirar dentro del sector, sin levantar las patas.
                let peck = (a * 9.0).sin().max(0.0);
                p.lean = 18.0 * k;
                p.chest = 26.0 * k + 5.0 * k * peck;
                p.neck = 34.0 * k + 8.0 * k * peck;
                p.head = 20.0 * k + 12.0 * k * peck;
                p.near_wing = 14.0 + 55.0 * k;
                p.far_wing = -10.0 + 60.0 * k;
            }
            Act::Shake => {
                let q = (a * 30.0).sin() * k;
                p.lean = 6.0 * q;
                p.chest = -10.0 * q;
                p.neck = 12.0 * q;
                p.head = -16.0 * q;
                p.near_wing = 14.0 + 50.0 * k + 35.0 * q;
                p.far_wing = -10.0 - 50.0 * k + 35.0 * q;
                p.stretch = 1.0 + 0.07 * q;
                p.eyes = Eyes::Closed;
            }
            Act::Scratch => {
                p.neck = 14.0 * k;
                p.head = 16.0 * k;
                p.lean = -5.0 * k;
                p.far_wing = -10.0 - 145.0 * k + 14.0 * k * (a * 18.0).sin();
                if k > 0.5 {
                    p.eyes = Eyes::Closed;
                }
            }
            Act::Flap => {
                let beat = (a * 15.0).sin();
                p.near_wing = 14.0 + k * (70.0 + 50.0 * beat);
                p.far_wing = -10.0 - k * (70.0 + 50.0 * beat);
                p.jump = -10.0 * k * beat.max(0.0);
                p.stretch = 1.0 + 0.05 * k * beat;
                p.chest = -9.0 * k;
                p.neck = -8.0 * k;
                p.beak = 20.0 * k;
                p.eyes = Eyes::Happy;
            }
            Act::Preen => {
                // Gira el cuello hacia el lomo.
                p.chest = -4.0 * k;
                p.neck = 30.0 * k;
                p.head = k * (38.0 + 9.0 * (a * 11.0).sin());
                p.near_wing = 14.0 + 40.0 * k;
                if k > 0.5 {
                    p.eyes = Eyes::Closed;
                }
            }
            Act::Yawn => {
                p.chest = -8.0 * k;
                p.neck = -12.0 * k;
                p.head = -20.0 * k;
                p.beak = 34.0 * k;
                p.stretch = 1.0 + 0.07 * k;
                p.near_wing = 14.0 + 48.0 * k;
                p.far_wing = -10.0 - 48.0 * k;
                if k > 0.4 {
                    p.eyes = Eyes::Closed;
                }
            }
            Act::Cheer => {
                let hop = (a * 7.5).sin().abs();
                p.jump = -14.0 * hop;
                p.stretch = 0.96 + 0.09 * hop;
                p.chest = -8.0;
                p.neck = -6.0;
                p.near_wing = 125.0 + 30.0 * (a * 18.0).sin();
                p.far_wing = -125.0 - 30.0 * (a * 18.0).sin();
                p.beak = 24.0;
                p.eyes = Eyes::Happy;
                p.near_foot.turn = 18.0 * hop;
                p.far_foot.turn = 18.0 * hop;
            }
            Act::Worry => {
                p.lean = -9.0 * k + 1.5 * (a * 40.0).sin();
                p.neck = 8.0 * k;
                p.head = 12.0 * (a * 7.0).sin() * k;
                p.near_wing = 14.0 + 30.0 * k;
                p.far_wing = -10.0 - 90.0 * k;
                p.eyes = Eyes::Worried;
                p.beak = 8.0;
            }
            Act::Dance => {
                let w = a * 8.0;
                p.lean = 12.0 * w.sin();
                p.chest = -16.0 * (w - 0.5).sin();
                p.neck = 14.0 * (w - 1.0).sin();
                p.jump = -9.0 * w.cos().abs();
                p.near_wing = 60.0 + 70.0 * w.sin();
                p.far_wing = -60.0 + 70.0 * w.sin();
                p.near_foot.lift = 9.0 * w.sin().max(0.0);
                p.far_foot.lift = 9.0 * (-w.sin()).max(0.0);
                p.eyes = Eyes::Happy;
                p.beak = 18.0;
            }
            Act::Sleep => {
                let breath = (t * 1.6).sin();
                p.chest = 8.0;
                p.neck = 18.0 + 2.0 * breath;
                p.head = 18.0 + 3.0 * breath;
                p.stretch = 0.9 + 0.025 * breath;
                p.near_wing = 8.0;
                p.far_wing = -6.0;
                p.eyes = Eyes::Closed;
            }
        }
        p
    }

    /// Lo que flota a su alrededor: gotas, nieve, confeti, signos.
    fn effects(&self, x: f32) -> String {
        let (act, lasts) = self.act();
        let (a, dir) = (self.in_act, self.dir);
        let mut out = String::new();
        // Partículas que se mueven mientras se apagan, en bucle.
        let mut dot = |i: usize, dx: f32, dy: f32, rise: f32, r: f32, color: &str| {
            let u = (a * 1.6 + i as f32 * 0.31) % 1.0;
            out.push_str(&format!(
                r#"<circle cx="{}" cy="{}" r="{r}" fill="{color}" opacity="{}"/>"#,
                x + dir * dx,
                FLOOR + dy - rise * u,
                1.0 - u
            ));
        };
        match act {
            Act::Slide => {
                for i in 0..6 {
                    dot(i, -50.0 - 9.0 * i as f32, -4.0, 18.0, 4.0, "#9cc3f0");
                }
            }
            Act::Shake => {
                for i in 0..8 {
                    let side = if i % 2 == 0 { -1.0 } else { 1.0 };
                    let dy = -50.0 - 11.0 * i as f32;
                    dot(i, side * (46.0 + 3.0 * i as f32), dy, -14.0, 3.0, "#4cb7f5");
                }
            }
            Act::Dive => {
                for i in 0..5 {
                    dot(i, 58.0 + 7.0 * i as f32, 4.0, 30.0, 3.0, "#0552ff");
                }
            }
            Act::Cheer | Act::Dance => {
                let colors = ["#0552ff", "#1ccbfa", "#f7b500", "#ff6f91"];
                for i in 0..10 {
                    let dx = -70.0 + 15.0 * i as f32;
                    let dy = -150.0 + 17.0 * (i % 3) as f32;
                    dot(i, dx, dy, -60.0, 3.5, colors[i % 4]);
                }
            }
            _ => {}
        }
        let head = x + dir * 40.0;
        match act {
            Act::Sleep => {
                for i in 0..3 {
                    let u = (self.time * 0.45 + i as f32 / 3.0) % 1.0;
                    let s = 5.0 + 7.0 * u;
                    out.push_str(&format!(
                        r##"<path d="M{} {}h{s}l-{s} {s}h{s}" fill="none" stroke="#5b7bb5" stroke-width="3" stroke-linejoin="round" opacity="{}"/>"##,
                        head + 18.0 * u,
                        FLOOR - 118.0 - 48.0 * u,
                        1.0 - u
                    ));
                }
            }
            Act::Worry => out.push_str(&format!(
                r##"<path d="M{} {}q9 13 0 17q-9-4 0-17Z" fill="#6fc8fa" stroke="#1f6fb0" stroke-width="1.5"/>"##,
                x - dir * 30.0,
                FLOOR - 146.0 + 12.0 * ((a * 1.4) % 1.0),
            )),
            Act::Scratch => out.push_str(&format!(
                r##"<path d="M{} {}q0-10 9-10t9 8q0 6-9 9v5m0 8v1" fill="none" stroke="#0552ff" stroke-width="4" stroke-linecap="round"/>"##,
                head + 10.0,
                FLOOR - 160.0 + 3.0 * (a * 5.0).sin(),
            )),
            Act::Cheer => {
                let u = smooth(a / lasts * 1.6);
                out.push_str(&format!(
                    r##"<g transform="translate({} {})" opacity="{}"><path d="M-14-19h19l9 9v29h-28Z" fill="#fff" stroke="#1b2333" stroke-width="2.5" stroke-linejoin="round"/><path d="M-8-1h16M-8 6h16M-8 13h10" stroke="#0552ff" stroke-width="2.5"/></g>"##,
                    x + dir * 78.0,
                    FLOOR - 40.0 - 60.0 * u,
                    ((1.0 - a / lasts) * 3.0).clamp(0.0, 1.0),
                ));
            }
            _ => {}
        }
        out
    }

    /// `still`: reducir movimiento. `progress` va de 0 a 1.
    pub fn svg(&self, still: bool, progress: f32) -> String {
        let (p, x, dir) = if still {
            (Pose::default(), WIDTH as f32 / 2.0, 1.0)
        } else {
            (self.pose(), self.x, self.dir)
        };
        let done = (progress.clamp(0.0, 1.0) * CELLS as f32) as usize;
        let cells: String = (0..CELLS)
            .map(|i| {
                let fill = if i < done { "#0552ff" } else { "#dde4ee" };
                format!(
                    r#"<rect x="{}" y="{}" width="26" height="16" rx="4" fill="{fill}"/>"#,
                    i * 30 + 7,
                    FLOOR + 8.0
                )
            })
            .collect();
        let effects = if still {
            String::new()
        } else {
            self.effects(x)
        };
        let shadow = 40.0 + p.roll.abs() * 0.3 + p.jump * 0.8;
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}">{cells}
<ellipse cx="{x}" cy="{sy}" rx="{shadow}" ry="6" fill="#1b2a47" opacity=".13"/>
<g transform="translate({x} {FLOOR}) scale({dir} 1)">{body}</g>
{effects}</svg>"##,
            sy = FLOOR + 1.0,
            body = draw(&p, [self.speed[5], self.speed[6]]),
        )
    }

    /// RGBA premultiplicado de `WIDTH`×`HEIGHT`.
    pub fn pixels(&self, still: bool, progress: f32) -> Option<Vec<u8>> {
        Some(render(&self.svg(still, progress))?.take())
    }
}

fn render(svg: &str) -> Option<tiny_skia::Pixmap> {
    // Sin texto ni imágenes externas: no hacen falta fuentes ni resolvedores.
    let (options, resolvers) = (usvg::Options::default(), usvg::Resolvers::default());
    let tree = usvg::Tree::from_str(svg, &options, &resolvers).ok()?;
    let size = tree.size().to_int_size();
    let mut image = tiny_skia::Pixmap::new(size.width(), size.height())?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut image.as_mut());
    Some(image)
}

const LINE: &str = "#141a29";

fn foot(f: &Foot, color: &str) -> String {
    format!(
        r##"<g transform="translate({} {}) rotate({})"><path d="M-9 0C-11-9 0-13 7-10L21-5Q26-1 21 1L15-1Q13 3 9 0L4 2Q0 0-3 2Z" fill="{color}" stroke="{LINE}" stroke-width="2.2" stroke-linejoin="round"/><path d="M4-5L15-2M1-3L9 0" stroke="#8d7482" stroke-width="1.4" fill="none" stroke-linecap="round"/></g>"##,
        f.x, -f.lift, f.turn
    )
}

type Point = (f32, f32);

fn add(a: Point, b: Point, k: f32) -> Point {
    (a.0 + b.0 * k, a.1 + b.1 * k)
}

/// Curva suave que pasa por todos los puntos (Catmull-Rom en tramos de Bézier).
fn curve(points: &[Point], closed: bool) -> String {
    let n = points.len() as isize;
    let at = |i: isize| {
        let i = if closed {
            i.rem_euclid(n)
        } else {
            i.clamp(0, n - 1)
        };
        points[i as usize]
    };
    let mut d = format!("M{:.1} {:.1}", points[0].0, points[0].1);
    for i in 0..if closed { n } else { n - 1 } {
        let (a, b, c, e) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        let one = add(b, (c.0 - a.0, c.1 - a.1), 1.0 / 6.0);
        let two = add(c, (e.0 - b.0, e.1 - b.1), -1.0 / 6.0);
        d.push_str(&format!(
            "C{:.1} {:.1} {:.1} {:.1} {:.1} {:.1}",
            one.0, one.1, two.0, two.1, c.0, c.1
        ));
    }
    if closed {
        d.push('Z');
    }
    d
}

/// Hacia arriba de la columna y hacia delante, para un ángulo en grados.
fn axes(degrees: f32) -> (Point, Point) {
    let (s, c) = degrees.to_radians().sin_cos();
    ((s, -c), (c, s))
}

/// Una aleta: dos tramos desde el hombro; la punta se retrasa al moverse.
/// Devuelve el dibujo y dónde está la punta.
fn wing(shoulder: Point, angle: f32, speed: f32, fill: &str) -> (String, Point) {
    let curl = (-speed * 0.06).clamp(-35.0, 35.0) - 10.0;
    // 0 cuelga; positivo la levanta hacia atrás.
    let way = |a: f32| {
        let (s, c) = a.to_radians().sin_cos();
        ((-s, c), (c, s))
    };
    let (d1, n1) = way(angle);
    let elbow = add(shoulder, d1, 25.0);
    let (d2, n2) = way(angle + curl);
    let tip = add(elbow, d2, 24.0);
    let outline = [
        add(shoulder, n1, 9.0),
        add(elbow, n1, 9.5),
        add(tip, n2, 3.0),
        add(tip, d2, 4.0),
        add(tip, n2, -3.0),
        add(elbow, n2, -8.0),
        add(shoulder, n1, -8.0),
        add(shoulder, d1, -7.0),
    ];
    let vein = [
        add(shoulder, d1, 9.0),
        add(elbow, n1, 2.0),
        add(tip, d2, -7.0),
    ];
    let svg = format!(
        r##"<path d="{}" fill="{fill}" stroke="{LINE}" stroke-width="2.3" stroke-linejoin="round"/><path d="{}" fill="none" stroke="#67738f" stroke-width="2.6" stroke-linecap="round"/>"##,
        curve(&outline, true),
        curve(&vein, false)
    );
    (svg, tip)
}

/// El pingüino mirando a la derecha, con el suelo en y = 0.
fn draw(p: &Pose, wing_speed: [f32; 2]) -> String {
    // La columna: de la cadera a la cabeza.
    let angles = [
        p.lean,
        p.lean + p.chest,
        p.lean + p.chest + p.neck,
        p.lean + p.chest + p.neck + p.head,
    ];
    let mut spine = [(0.0, -23.0); 5];
    for (i, length) in [27.0, 27.0, 21.0, 17.0].into_iter().enumerate() {
        let (up, _) = axes(angles[i]);
        spine[i + 1] = add(spine[i], up, length * p.stretch);
    }
    // En cada nudo, la dirección media de los dos tramos que junta.
    let joint = [
        angles[0],
        (angles[0] + angles[1]) / 2.0,
        (angles[1] + angles[2]) / 2.0,
        (angles[2] + angles[3]) / 2.0,
        angles[3],
    ];
    let wide = 2.0 - p.stretch;
    let back = [26.0, 30.0, 25.0, 21.0, 25.0];
    let front = [26.0, 31.0, 26.0, 17.0, 23.0];
    let side = |i: usize, k: f32| add(spine[i], axes(joint[i]).1, k * wide);
    let (bottom_up, _) = axes(angles[0]);
    let (top_up, top_front) = axes(angles[3]);
    let mut outline = vec![add(spine[0], bottom_up, -19.0)];
    outline.extend((0..5).map(|i| side(i, -back[i])));
    outline.push(add(add(spine[4], top_up, 25.0), top_front, -8.0));
    outline.push(add(add(spine[4], top_up, 24.0), top_front, 9.0));
    outline.extend((0..5).rev().map(|i| side(i, front[i])));
    let body = curve(&outline, true);
    let belly = curve(
        &[
            side(3, front[3] * 0.55),
            side(2, front[2] * 0.93),
            side(1, front[1] * 0.93),
            side(0, front[0] * 0.9),
            add(spine[0], bottom_up, -15.0),
            side(0, -9.0),
            side(1, -11.0),
            side(2, -5.0),
        ],
        true,
    );
    // La herradura del pecho, propia de la especie (aquí, del color del logo).
    let stripe = curve(
        &[
            side(2, front[2] * 0.97),
            side(2, 2.0),
            side(1, -13.0),
            side(0, -10.0),
            add(spine[0], bottom_up, -12.0),
        ],
        false,
    );
    let spots: String = [
        (1, 13.0, 4.0),
        (1, 21.0, -8.0),
        (0, 8.0, 3.0),
        (1, 9.0, 13.0),
    ]
    .iter()
    .map(|&(i, out, up)| {
        let at = add(side(i, out), axes(joint[i]).0, up);
        format!(
            r##"<circle cx="{:.1}" cy="{:.1}" r="1.5" fill="#39435c"/>"##,
            at.0, at.1
        )
    })
    .collect();
    let tail_up = axes(angles[0]).0;
    let tail = [
        add(side(0, -20.0), tail_up, 2.0),
        add(side(0, -44.0), tail_up, -18.0),
        add(side(0, -16.0), tail_up, -15.0),
    ];

    let eye = match p.eyes {
        Eyes::Open | Eyes::Wide | Eyes::Worried => {
            let s = if p.eyes == Eyes::Wide { 1.15 } else { 1.0 };
            let brow = if p.eyes == Eyes::Worried {
                r##"<path d="M9-129L29-121" stroke="#fff" stroke-width="3" fill="none" stroke-linecap="round"/>"##
            } else {
                ""
            };
            format!(
                r##"<g transform="translate(19 -109) scale({s})"><ellipse rx="9.5" ry="11.5" fill="#fff" stroke="{LINE}" stroke-width="2"/><ellipse cx="1.5" cy="1" rx="7" ry="9" fill="#6b3b24"/><ellipse cx="2" cy="1.5" rx="4" ry="5.5" fill="#120b0a"/><circle cx="4.5" cy="-4" r="3" fill="#fff"/><circle cx="-1.5" cy="4.5" r="1.5" fill="#fff"/></g>{brow}"##
            )
        }
        Eyes::Closed => r##"<path d="M10-108Q19-102 28-108" stroke="#fff" stroke-width="3.5" fill="none" stroke-linecap="round"/>"##.into(),
        Eyes::Happy => r##"<path d="M10-106Q19-118 28-106" stroke="#fff" stroke-width="4" fill="none" stroke-linecap="round"/>"##.into(),
    };

    let (far, _) = wing(side(2, 15.0), p.far_wing, wing_speed[1], "#232b40");
    let (near, hand) = wing(side(2, -9.0), p.near_wing, wing_speed[0], "#2c354c");
    let glass = if p.glass {
        let (x, y) = hand;
        format!(
            r##"<g transform="translate({x:.1} {y:.1})"><path d="M0 0L11-11" stroke="{LINE}" stroke-width="11" stroke-linecap="round"/><path d="M0 0L11-11" stroke="#b0702f" stroke-width="6" stroke-linecap="round"/><circle cx="24" cy="-24" r="19" fill="#bfe8ff" fill-opacity=".45" stroke="{LINE}" stroke-width="8"/><circle cx="24" cy="-24" r="19" fill="none" stroke="#d5dce8" stroke-width="4"/><path d="M13-29Q16-37 25-38" fill="none" stroke="#fff" stroke-width="3.5" stroke-linecap="round"/></g>"##
        )
    } else {
        String::new()
    };
    let feet = foot(&p.far_foot, "#4d3d48") + &foot(&p.near_foot, "#66505e");
    // De panza las patas van con el cuerpo; si no, se quedan en el suelo.
    let lying = p.roll > 40.0;
    let planted = if lying {
        String::new()
    } else {
        format!(r#"<g transform="translate(0 {})">{feet}</g>"#, p.jump)
    };
    let carried = if lying { feet.as_str() } else { "" };
    format!(
        r##"<defs>
<linearGradient id="back" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#56617c"/><stop offset=".45" stop-color="#313a52"/><stop offset="1" stop-color="#1d2437"/></linearGradient>
<linearGradient id="belly" x1="1" y1="0" x2="0" y2="1"><stop offset=".35" stop-color="#ffffff"/><stop offset="1" stop-color="#d3ddee"/></linearGradient>
</defs>
{planted}<g transform="translate(0 {shift}) rotate({roll} 0 -45)">
{carried}{far}
<path d="{tail}" fill="#222a3e" stroke="{LINE}" stroke-width="2.2" stroke-linejoin="round"/>
<path d="{body}" fill="url(#back)" stroke="{LINE}" stroke-width="2.5" stroke-linejoin="round"/>
<path d="{belly}" fill="url(#belly)"/>
<path d="{stripe}" fill="none" stroke="#0552ff" stroke-width="7" stroke-linecap="round"/>
{spots}
<g transform="translate({hx:.1} {hy:.1}) rotate({turn}) scale(.8) translate(-7 110)">
<path d="M-6-142Q-8-154 2-157Q-1-150 4-147Q9-156 18-154Q11-149 12-143" fill="#313a52" stroke="{LINE}" stroke-width="2" stroke-linejoin="round"/>
<path d="M31-128C12-142-11-127-11-108C-11-90 8-81 30-83" fill="none" stroke="#fff" stroke-width="7" stroke-linecap="round"/>
<ellipse cx="33" cy="-100" rx="8" ry="11" fill="#f4a9b4"/>
<g transform="translate(31 -98) scale(.9) translate(-31 98)"><g transform="rotate({beak} 32 -93)"><path d="M31-94Q48-93 61-90Q50-82 31-87Z" fill="#3a404f" stroke="{LINE}" stroke-width="2" stroke-linejoin="round"/></g>
<path d="M30-108C48-112 63-103 68-91Q70-85 64-88C54-94 42-93 30-93Z" fill="#272d3b" stroke="{LINE}" stroke-width="2" stroke-linejoin="round"/>
<path d="M52-103Q55-98 53-94" fill="none" stroke="#c9cfdc" stroke-width="3" stroke-linecap="round"/></g>
<ellipse cx="14" cy="-92" rx="7" ry="4" fill="#ff7d93" opacity=".55"/>
{eye}
</g>
{near}{glass}
</g>"##,
        shift = p.drop + p.jump,
        roll = p.roll,
        tail = curve(&tail, false) + "Z",
        hx = spine[4].0,
        hy = spine[4].1,
        turn = angles[3],
        beak = p.beak,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_draws_inside_the_canvas() {
        let mut p = Penguin::default();
        for mood in [
            Mood::Idle,
            Mood::Walk,
            Mood::Found,
            Mood::Damaged,
            Mood::Done,
            Mood::Sleep,
        ] {
            for step in 0..WORK.len() {
                for moment in [0.0, 0.4, 0.9, 1.3] {
                    (p.mood, p.step, p.in_act, p.time) = (mood, step, moment, moment);
                    p.body = p.target().sprung();
                    let pixels = p.pixels(false, 0.5).expect("SVG válido");
                    let top = &pixels[..WIDTH as usize * 4];
                    assert!(top.iter().all(|&b| b == 0), "cabeza cortada");
                    assert!(pixels.iter().any(|&b| b != 0));
                }
            }
        }
    }

    /// Fotogramas seguidos, con la animación corriendo de verdad:
    /// `BLUELESS_SHEET=hoja.png cargo test -p blueless-gui sheet -- --ignored`.
    #[test]
    #[ignore]
    fn sheet() {
        // (ánimo, acción, primer instante, separación entre fotogramas)
        let rows = [
            (Mood::Walk, 0, 1.0, 0.11),
            (Mood::Walk, 1, 0.1, 0.5),
            (Mood::Walk, 3, 0.1, 0.4),
            (Mood::Walk, 6, 0.1, 0.45),
            (Mood::Walk, 11, 0.1, 0.4),
            (Mood::Found, 0, 0.1, 0.22),
        ];
        let mut cells = String::new();
        for (row, &(mood, step, first, gap)) in rows.iter().enumerate() {
            let mut p = Penguin::default();
            (p.mood, p.step) = (mood, step);
            let mut clock = 0.0;
            for shot in 0..6 {
                let until = first + gap * shot as f32;
                while clock < until {
                    p.advance(1.0 / 30.0, true);
                    clock += 1.0 / 30.0;
                }
                (p.x, p.dir) = (100.0, 1.0);
                let place = format!(r#"<svg x="{}" y="{}" width="230""#, shot * 232, row * 218);
                cells += &p.svg(false, 0.3).replacen("<svg", &place, 1).replacen(
                    &format!(r#" width="{WIDTH}""#),
                    "",
                    1,
                );
            }
        }
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="1392" height="1308"><rect width="1392" height="1308" fill="#fff"/>{cells}</svg>"##
        );
        let path = std::env::var("BLUELESS_SHEET").expect("BLUELESS_SHEET");
        render(&svg).expect("SVG válido").save_png(path).unwrap();
    }
}
