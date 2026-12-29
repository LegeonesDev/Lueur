use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Rgb = Rgb { r: 0, g: 0, b: 0 };

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn from_f(r: f32, g: f32, b: f32) -> Self {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        Self::new(c(r), c(g), c(b))
    }

    /// Teinte, saturation et valeur, toutes entre 0 et 1.
    pub fn from_hsv(h: f32, s: f32, v: f32) -> Self {
        let h = h.rem_euclid(1.0) * 6.0;
        let f = h.fract();
        let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
        match h as u32 {
            0 => Self::from_f(v, t, p),
            1 => Self::from_f(q, v, p),
            2 => Self::from_f(p, v, t),
            3 => Self::from_f(p, q, v),
            4 => Self::from_f(t, p, v),
            _ => Self::from_f(v, p, q),
        }
    }

    pub fn to_hsv(self) -> (f32, f32, f32) {
        let (r, g, b) = (self.r as f32 / 255.0, self.g as f32 / 255.0, self.b as f32 / 255.0);
        let max = r.max(g).max(b);
        let d = max - r.min(g).min(b);
        let h = if d == 0.0 {
            0.0
        } else if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        (h / 6.0, if max == 0.0 { 0.0 } else { d / max }, max)
    }

    /// Couleur d'écran -> puissance de LED. Une LED est linéaire, un écran non :
    /// sans ça, un rouge à peine mélangé (255, 30, 30) sort rose ou orange.
    pub fn to_led(self) -> Self {
        let c = |v: u8| ((v as f32 / 255.0).powf(2.2) * 255.0 + 0.5) as u8;
        Self::new(c(self.r), c(self.g), c(self.b))
    }

    /// Compense des LED dont une couleur est plus faible. La composante la plus
    /// forte garde sa puissance : un rouge pur reste donc inchangé.
    pub fn balance(self, gain: [f32; 3]) -> Self {
        let v = [self.r as f32 * gain[0], self.g as f32 * gain[1], self.b as f32 * gain[2]];
        let (before, after) = (self.r.max(self.g).max(self.b) as f32, v[0].max(v[1]).max(v[2]));
        if after <= 0.0 {
            return self;
        }
        let c = |x: f32| (x * before / after + 0.5) as u8;
        Self::new(c(v[0]), c(v[1]), c(v[2]))
    }

    pub fn scale(self, k: f32) -> Self {
        let c = |v: u8| (v as f32 * k.clamp(0.0, 1.0) + 0.5) as u8;
        Self::new(c(self.r), c(self.g), c(self.b))
    }

    pub fn mix(self, o: Rgb, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let c = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t + 0.5) as u8;
        Self::new(c(self.r, o.r), c(self.g, o.g), c(self.b, o.b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balance_keeps_pure_colors_and_peak() {
        let g = [0.5, 0.4, 1.0];
        for c in [Rgb::new(255, 0, 0), Rgb::new(0, 90, 0), Rgb::new(0, 0, 255), Rgb::BLACK] {
            assert_eq!(c.balance(g), c);
        }
        assert_eq!(Rgb::new(255, 255, 255).balance(g), Rgb::new(128, 102, 255));
        assert_eq!(Rgb::new(9, 8, 7).balance([1.0; 3]), Rgb::new(9, 8, 7));
    }

    #[test]
    fn led_conversion() {
        assert_eq!(Rgb::new(255, 30, 0).to_led(), Rgb::new(255, 2, 0));
        assert!((54..58).contains(&Rgb::new(128, 0, 0).to_led().r));
    }

    #[test]
    fn hsv_round_trip() {
        for c in [Rgb::new(255, 0, 0), Rgb::new(12, 200, 99), Rgb::new(255, 255, 255), Rgb::BLACK, Rgb::new(90, 20, 250)] {
            let (h, s, v) = c.to_hsv();
            let back = Rgb::from_hsv(h, s, v);
            for (a, b) in [(c.r, back.r), (c.g, back.g), (c.b, back.b)] {
                assert!((a as i32 - b as i32).abs() <= 1, "{c:?} -> {back:?}");
            }
        }
    }

    #[test]
    fn mix_and_scale_bounds() {
        assert_eq!(Rgb::new(255, 0, 10).mix(Rgb::new(0, 255, 10), 1.0), Rgb::new(0, 255, 10));
        assert_eq!(Rgb::new(255, 100, 0).scale(0.0), Rgb::BLACK);
        assert_eq!(Rgb::new(255, 100, 0).scale(9.0), Rgb::new(255, 100, 0));
    }
}
