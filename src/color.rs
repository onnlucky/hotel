// Colors as CSS writes them, for Image and for a Canvas drawn by the VM itself (src/raster):
// "#f80", "#ff8800", "tomato", "rgb(255 136 0 / 50%)", "rgba(255, 136, 0, 0.5)", "hsl(30, 100%, 50%)",
// "hwb(30 0% 0%)".

/// a color, not premultiplied: 8 bits a channel, alpha from 0 to 1
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

impl Rgba {
    pub const BLACK: Rgba = Rgba { r: 0, g: 0, b: 0, a: 1.0 };
    pub const TRANSPARENT: Rgba = Rgba { r: 0, g: 0, b: 0, a: 0.0 };

    /// as a canvas gives it back: "#ff8800", or "rgba(255, 136, 0, 0.5)" when it is not opaque
    pub fn css(&self) -> String {
        if self.a >= 1.0 {
            return format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b);
        }
        // the least digits that give the same 8 bits
        let byte = (self.a * 255.0).round();
        let two = (self.a * 100.0).round() / 100.0;
        let a = if (two * 255.0).round() == byte { two } else { (self.a * 1000.0).round() / 1000.0 };
        format!("rgba({}, {}, {}, {})", self.r, self.g, self.b, a)
    }
}

/// a color from its text, None when it is not one
pub fn parse(text: &str) -> Option<Rgba> {
    let s = text.trim().to_ascii_lowercase();
    if let Some(hex) = s.strip_prefix('#') {
        let d: Vec<u8> = hex.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
        let at = |i: usize| match d.len() {
            3 | 4 => d.get(i).map(|d| d * 17),
            _ => Some(d.get(i * 2)? * 16 + d.get(i * 2 + 1)?),
        };
        if !matches!(d.len(), 3 | 4 | 6 | 8) {
            return None;
        }
        return Some(Rgba { r: at(0)?, g: at(1)?, b: at(2)?, a: at(3).map_or(1.0, |a| a as f32 / 255.0) });
    }
    if let Some((name, rest)) = s.split_once('(') {
        return function(name, rest.strip_suffix(')')?);
    }
    match s.as_str() {
        "transparent" => return Some(Rgba::TRANSPARENT),
        "currentcolor" => return Some(Rgba::BLACK),
        _ => {}
    }
    let i = NAMES.binary_search_by(|(n, _)| (*n).cmp(&s)).ok()?;
    let c = NAMES[i].1;
    Some(Rgba { r: (c >> 16) as u8, g: (c >> 8) as u8, b: c as u8, a: 1.0 })
}

/// rgb(...), hsl(...) and hwb(...), with commas or with spaces and a `/`
fn function(name: &str, args: &str) -> Option<Rgba> {
    let parts: Vec<&str> = args.split(|c: char| c == ',' || c == '/' || c.is_whitespace()).filter(|p| !p.is_empty()).collect();
    if !(3..=4).contains(&parts.len()) {
        return None;
    }
    // a number, or a percentage of `whole`
    let number = |p: &str, whole: f64| -> Option<f64> {
        if p == "none" {
            return Some(0.0);
        }
        match p.strip_suffix('%') {
            Some(n) => Some(n.parse::<f64>().ok()? / 100.0 * whole),
            None => p.parse::<f64>().ok(),
        }
        .filter(|n| n.is_finite())
    };
    let a = parts.get(3).map_or(Some(1.0), |p| number(p, 1.0))?.clamp(0.0, 1.0) as f32;
    let byte = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    let rgb = match name {
        "rgb" | "rgba" => [number(parts[0], 255.0)?, number(parts[1], 255.0)?, number(parts[2], 255.0)?],
        "hsl" | "hsla" | "hwb" => {
            let h = hue(parts[0])?;
            let part = |p: &str| number(p.strip_suffix('%').unwrap_or(p), 1.0).map(|n| (n / 100.0).clamp(0.0, 1.0));
            let (x, y) = (part(parts[1])?, part(parts[2])?);
            let hsl = |s: f64, l: f64| {
                [0.0, 8.0, 4.0].map(|n: f64| {
                    let k = (n + h / 30.0) % 12.0;
                    l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
                })
            };
            let c = if name != "hwb" {
                hsl(x, y)
            } else if x + y >= 1.0 {
                [x / (x + y); 3]
            } else {
                hsl(1.0, 0.5).map(|c| c * (1.0 - x - y) + x)
            };
            c.map(|c| c * 255.0)
        }
        _ => return None,
    };
    Some(Rgba { r: byte(rgb[0]), g: byte(rgb[1]), b: byte(rgb[2]), a })
}

/// an angle in degrees, from 0 to 360
fn hue(p: &str) -> Option<f64> {
    Some(angle(p)?.to_degrees().rem_euclid(360.0))
}

/// an angle in radians: "90deg", "0.25turn", "1.5rad", "100grad", without a unit in degrees
pub fn angle(p: &str) -> Option<f64> {
    let units = [("grad", 0.9), ("deg", 1.0), ("turn", 360.0), ("rad", 180.0 / std::f64::consts::PI)];
    let (n, f) = units.iter().find_map(|(u, f)| p.strip_suffix(u).map(|n| (n, *f))).unwrap_or((p, 1.0));
    n.parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| (n * f).to_radians())
}

/// the names of CSS, sorted
const NAMES: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff), ("antiquewhite", 0xfaebd7), ("aqua", 0x00ffff), ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff), ("beige", 0xf5f5dc), ("bisque", 0xffe4c4), ("black", 0x000000),
    ("blanchedalmond", 0xffebcd), ("blue", 0x0000ff), ("blueviolet", 0x8a2be2), ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887), ("cadetblue", 0x5f9ea0), ("chartreuse", 0x7fff00), ("chocolate", 0xd2691e),
    ("coral", 0xff7f50), ("cornflowerblue", 0x6495ed), ("cornsilk", 0xfff8dc), ("crimson", 0xdc143c),
    ("cyan", 0x00ffff), ("darkblue", 0x00008b), ("darkcyan", 0x008b8b), ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9), ("darkgreen", 0x006400), ("darkgrey", 0xa9a9a9), ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b), ("darkolivegreen", 0x556b2f), ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc), ("darkred", 0x8b0000), ("darksalmon", 0xe9967a), ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b), ("darkslategray", 0x2f4f4f), ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1), ("darkviolet", 0x9400d3), ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff), ("dimgray", 0x696969), ("dimgrey", 0x696969), ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222), ("floralwhite", 0xfffaf0), ("forestgreen", 0x228b22), ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc), ("ghostwhite", 0xf8f8ff), ("gold", 0xffd700), ("goldenrod", 0xdaa520),
    ("gray", 0x808080), ("green", 0x008000), ("greenyellow", 0xadff2f), ("grey", 0x808080),
    ("honeydew", 0xf0fff0), ("hotpink", 0xff69b4), ("indianred", 0xcd5c5c), ("indigo", 0x4b0082),
    ("ivory", 0xfffff0), ("khaki", 0xf0e68c), ("lavender", 0xe6e6fa), ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00), ("lemonchiffon", 0xfffacd), ("lightblue", 0xadd8e6), ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff), ("lightgoldenrodyellow", 0xfafad2), ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90), ("lightgrey", 0xd3d3d3), ("lightpink", 0xffb6c1), ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa), ("lightskyblue", 0x87cefa), ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899), ("lightsteelblue", 0xb0c4de), ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00), ("limegreen", 0x32cd32), ("linen", 0xfaf0e6), ("magenta", 0xff00ff),
    ("maroon", 0x800000), ("mediumaquamarine", 0x66cdaa), ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3), ("mediumpurple", 0x9370db), ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee), ("mediumspringgreen", 0x00fa9a), ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585), ("midnightblue", 0x191970), ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1), ("moccasin", 0xffe4b5), ("navajowhite", 0xffdead), ("navy", 0x000080),
    ("oldlace", 0xfdf5e6), ("olive", 0x808000), ("olivedrab", 0x6b8e23), ("orange", 0xffa500),
    ("orangered", 0xff4500), ("orchid", 0xda70d6), ("palegoldenrod", 0xeee8aa), ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee), ("palevioletred", 0xdb7093), ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9), ("peru", 0xcd853f), ("pink", 0xffc0cb), ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6), ("purple", 0x800080), ("rebeccapurple", 0x663399), ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f), ("royalblue", 0x4169e1), ("saddlebrown", 0x8b4513), ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460), ("seagreen", 0x2e8b57), ("seashell", 0xfff5ee), ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0), ("skyblue", 0x87ceeb), ("slateblue", 0x6a5acd), ("slategray", 0x708090),
    ("slategrey", 0x708090), ("snow", 0xfffafa), ("springgreen", 0x00ff7f), ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c), ("teal", 0x008080), ("thistle", 0xd8bfd8), ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0), ("violet", 0xee82ee), ("wheat", 0xf5deb3), ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5), ("yellow", 0xffff00), ("yellowgreen", 0x9acd32),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn css(s: &str) -> String {
        parse(s).map_or("none".into(), |c| c.css())
    }

    #[test]
    fn colors() {
        assert!(NAMES.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(css("tomato"), "#ff6347");
        assert_eq!(css("RebeccaPurple"), "#663399");
        assert_eq!(css("#f80"), "#ff8800");
        assert_eq!(css("#ff880080"), "rgba(255, 136, 0, 0.5)");
        assert_eq!(css("rgb(255, 136, 0)"), "#ff8800");
        assert_eq!(css("rgba(255, 136, 0, 0.25)"), "rgba(255, 136, 0, 0.25)");
        assert_eq!(css("rgb(100% 0% 0% / 50%)"), "rgba(255, 0, 0, 0.5)");
        assert_eq!(css("hsl(120, 100%, 25%)"), "#008000");
        assert_eq!(css("hsl(0.5turn 100% 50%)"), "#00ffff");
        assert_eq!(css("hwb(0 100% 0%)"), "#ffffff");
        assert_eq!(css("transparent"), "rgba(0, 0, 0, 0)");
        assert_eq!(css("nope"), "none");
        assert_eq!(css("#12"), "none");
        assert_eq!(css("#ééé"), "none");
    }
}
