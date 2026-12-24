//! A PDF's shadings as an SVG has them: gradients along a line or between two
//! circles (tikz's, beamer's), and pictures of the others.

use super::svg::{matrix, num, places};
use hayro_svg::hayro_interpret::pattern::ShadingPattern;
use hayro_svg::hayro_interpret::shading::ShadingType;
use image::{DynamicImage, RgbaImage};
use kurbo::{Affine, Point, Rect};
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};

/// What a definition written out is known by.
pub fn key(t: &str) -> u128 {
    let half = |more: u8| {
        let mut h = DefaultHasher::new();
        (more, t).hash(&mut h);
        h.finish() as u128
    };
    half(0) << 64 | half(1)
}

/// The gradient, `{ID}` for its name, in the space that `back` goes to from
/// the page's. None: an SVG has none such.
pub fn gradient(s: &ShadingPattern, back: Affine) -> Option<String> {
    let ShadingType::RadialAxial {
        coords: c,
        domain,
        function,
        extend,
        axial,
    } = s.shading.shading_type.as_ref()
    else {
        return None;
    };
    if s.transfer_function.is_some() {
        return None;
    }
    let space = &s.shading.color_space;
    let color = |t: f64| {
        let t = domain[0] + (domain[1] - domain[0]) * t as f32;
        let v = function.eval(&[t].into_iter().collect())?;
        let c = space.to_rgba(&v, 1.0, false).components();
        Some([c[0], c[1], c[2]].map(|v| v as f64 * 255.0))
    };
    let mut stops = stops(color)?;
    let mut extend = *extend;
    let at = back * s.matrix;
    let mut out = String::new();
    let mut set = |name: &str, v: f64| {
        let _ = write!(out, " {name}=\"");
        num(&mut out, v, places(at));
        out.push('"');
    };
    let kind = if *axial {
        for (name, v) in ["x1", "y1", "x2", "y2"].into_iter().zip(c) {
            set(name, *v as f64);
        }
        "linearGradient"
    } else {
        let mut from = (Point::new(c[0] as f64, c[1] as f64), c[2] as f64);
        let mut to = (Point::new(c[3] as f64, c[4] as f64), c[5] as f64);
        if from.1 > to.1 {
            (from, to) = (to, from);
            extend.reverse();
            stops.reverse();
            stops.iter_mut().for_each(|s| s.0 = 1.0 - s.0);
        }
        // (an SVG's inner circle is a point, inside the outer one)
        if from.0.distance(to.0) + from.1 > to.1 * 0.999 {
            return None;
        }
        let first = -from.1 / (to.1 - from.1);
        let point = from.0.lerp(to.0, first);
        stops
            .iter_mut()
            .for_each(|s| s.0 = (s.0 - first) / (1.0 - first));
        for (name, v) in [("cx", to.0.x), ("cy", to.0.y), ("r", to.1)] {
            set(name, v);
        }
        if point != to.0 {
            set("fx", point.x);
            set("fy", point.y);
        }
        "radialGradient"
    };
    let mut whole = format!(
        "<{kind} id=\"{{ID}}\" gradientUnits=\"userSpaceOnUse\"{out} gradientTransform=\"{}\">",
        matrix(at)
    );
    // Beyond an end that does not go on is the ground, or nothing.
    let ground = s.shading.background.as_ref();
    let ground = ground.map(|b| space.to_rgba(b, 1.0, false).components());
    let mut stop = |at: f64, c: Option<[f64; 3]>| {
        whole.push_str("<stop offset=\"");
        num(&mut whole, at, 5);
        match c {
            Some(c) => {
                let [r, g, b] = c.map(|v| v.round().clamp(0.0, 255.0) as u8);
                let _ = write!(whole, "\" stop-color=\"#{r:02x}{g:02x}{b:02x}\"/>");
            }
            None => whole.push_str("\" stop-opacity=\"0\"/>"),
        }
    };
    let ground = ground.map(|c| [c[0], c[1], c[2]].map(|v| v as f64 * 255.0));
    if !extend[0] {
        stop(stops[0].0, ground);
    }
    for (at, c) in &stops {
        stop(*at, Some(*c));
    }
    if !extend[1] {
        stop(stops[stops.len() - 1].0, ground);
    }
    let _ = write!(whole, "</{kind}>");
    Some(whole)
}

type Stop = (f64, [f64; 3]);

/// Whether `s` is on the straight way from `a` to `b` (the colours are whole
/// numbers, each up to a half off).
fn on_the_way(a: &Stop, b: &Stop, s: &Stop) -> bool {
    let f = (s.0 - a.0) / (b.0 - a.0);
    (0..3).all(|i| (a.1[i] + (b.1[i] - a.1[i]) * f - s.1[i]).abs() <= 1.01)
}

/// The colours from 0 to 1, as many as it takes for the ones between them to
/// be the straight way.
fn stops(color: impl Fn(f64) -> Option<[f64; 3]>) -> Option<Vec<Stop>> {
    const FIRST: usize = 32;
    const FINEST: f64 = 1.0 / 4096.0;
    let stop = |t: f64| Some((t, color(t)?));
    let mut all = vec![stop(0.0)?];
    for i in 0..FIRST {
        // (the parts still to look at, the next one last)
        let mut ends = vec![stop((i + 1) as f64 / FIRST as f64)?];
        while let Some(b) = ends.last() {
            let a = &all[all.len() - 1];
            let mid = stop((a.0 + b.0) / 2.0)?;
            let quarters = [stop((a.0 + mid.0) / 2.0)?, stop((mid.0 + b.0) / 2.0)?];
            let straight = on_the_way(a, b, &mid) && quarters.iter().all(|q| on_the_way(a, b, q));
            if straight || b.0 - a.0 <= FINEST {
                all.extend(ends.pop());
            } else {
                ends.push(mid);
            }
        }
    }
    let mut out = vec![all[0]];
    let mut from = 0;
    while from + 1 < all.len() {
        let mut to = from + 1;
        while to + 1 < all.len()
            && (all[from + 1..=to].iter()).all(|s| on_the_way(&all[from], &all[to + 1], s))
        {
            to += 1;
        }
        out.push(all[to]);
        from = to;
    }
    Some(out)
}

/// The shading on `area` of the page, dot by dot, and where the picture goes.
pub fn dots(s: &ShadingPattern, area: Rect) -> Option<(DynamicImage, Affine)> {
    let area = area.expand();
    if area.width() < 1.0 || area.height() < 1.0 {
        return None;
    }
    let fine = if area.area() < 100_000.0 { 2.0 } else { 1.0 };
    let to_dots = Affine::scale(fine) * Affine::translate(-area.origin().to_vec2());
    let mut there = s.clone();
    there.matrix = to_dots * there.matrix;
    let there = there.encode();
    let size = [area.width(), area.height()].map(|v| (v * fine).round() as u32);
    let image = RgbaImage::from_fn(size[0], size[1], |x, y| {
        let at = there.base_transform * Point::new(x as f64 + 0.5, y as f64 + 0.5);
        let c = there.sample(at);
        image::Rgba(c.map(|v| (v * 255.0 + 0.5) as u8))
    });
    Some((DynamicImage::ImageRgba8(image), to_dots.inverse()))
}
