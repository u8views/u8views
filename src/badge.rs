//! SVG badges. The layout of the day / week / month / combined badges must not change (README files
//! all over GitHub embed them); the flat "Total views" badge measures its text with a width table instead of a font file.

use askama::Template;

use crate::db::views::ViewCounts;
use crate::text;

/// Everything above this many views in the current hour is served as a 1x1 pixel instead of a badge (a traffic limit).
pub const HOUR_VIEWS_PIXEL_LIMIT: i64 = 1024;

#[derive(Template)]
#[template(path = "badge/pixel.svg")]
struct Pixel;

/// One "label | count" badge at `x`: the dark part with the label and the blue part with the count.
struct Part {
    clip_id: &'static str,
    label: &'static str,
    count: String,
    x: u32,
    label_width: u32,
    count_width: u32,
    label_x: f64,
    count_x: f64,
}

impl Part {
    fn width(&self) -> u32 {
        self.label_width + self.count_width
    }
}

#[derive(Template)]
#[template(path = "badge/single.svg")]
struct Single {
    part: Part,
}

#[derive(Template)]
#[template(path = "badge/all.svg")]
struct All {
    parts: Vec<Part>,
    width: u32,
}

#[derive(Template)]
#[template(path = "badge/flat.svg")]
struct Flat<'a> {
    label: &'a str,
    value: &'a str,
    value_color: &'a str,
    label_width: u32,
    value_width: u32,
    width: u32,
    label_x: f64,
    value_x: f64,
}

pub fn pixel() -> Result<String, askama::Error> {
    Pixel.render()
}

pub fn day(count: i64) -> Result<String, askama::Error> {
    single("badge-day", text::BADGE_VIEWS_PER_DAY, count)
}

pub fn week(count: i64) -> Result<String, askama::Error> {
    single("badge-week", text::BADGE_VIEWS_PER_WEEK, count)
}

pub fn month(count: i64) -> Result<String, askama::Error> {
    single("badge-month", text::BADGE_VIEWS_PER_MONTH, count)
}

/// Font size of the day / week / month badges, in pixels.
const SINGLE_FONT_SIZE: u32 = 14;
/// Smallest width of the blue (count) part. A bigger count widens it.
const SINGLE_MIN_COUNT_WIDTH: u32 = 54;
/// Smallest width of the dark (label) part of a lone badge; a longer label widens it.
const SINGLE_MIN_LABEL_WIDTH: u32 = 112;
/// Horizontal room around the text of a part of these badges, in pixels.
const SINGLE_PADDING: u32 = 16;
/// Gap between the badges of the combined one, in pixels.
const ALL_GAP: u32 = 5;

/// A badge as wide as its text: a long label ("Views per month") or a big count must not run out of its part.
fn part(
    clip_id: &'static str,
    label: &'static str,
    count: i64,
    x: u32,
    min_label_width: u32,
) -> Part {
    let count = count.to_string();
    let label_width =
        (text_width_at(label, SINGLE_FONT_SIZE) + SINGLE_PADDING).max(min_label_width);
    let count_width =
        (text_width_at(&count, SINGLE_FONT_SIZE) + SINGLE_PADDING).max(SINGLE_MIN_COUNT_WIDTH);
    Part {
        clip_id,
        label,
        count,
        x,
        label_width,
        count_width,
        label_x: f64::from(x) + f64::from(label_width) / 2.0 + 1.5,
        count_x: f64::from(x) + f64::from(label_width) + f64::from(count_width) / 2.0 - 1.0,
    }
}

fn single(clip_id: &'static str, label: &'static str, count: i64) -> Result<String, askama::Error> {
    Single {
        part: part(clip_id, label, count, 0, SINGLE_MIN_LABEL_WIDTH),
    }
    .render()
}

pub fn all(counts: ViewCounts) -> Result<String, askama::Error> {
    // (clip id, label, count, smallest label width): the labels are short ("per week"), so these are narrower than a lone badge
    let specs = [
        ("badge-day", text::BADGE_VIEWS_PER_DAY, counts.day, 112),
        ("badge-week", text::BADGE_PER_WEEK, counts.week, 81),
        ("badge-month", text::BADGE_PER_MONTH, counts.month, 89),
        ("badge-total", text::BADGE_TOTAL, counts.total, 53),
    ];
    let mut parts = Vec::with_capacity(specs.len());
    let mut x = 0;
    for (clip_id, label, count, min_label_width) in specs {
        let next = part(clip_id, label, count, x, min_label_width);
        x += next.width() + ALL_GAP;
        parts.push(next);
    }
    All {
        parts,
        width: x - ALL_GAP,
    }
    .render()
}

pub fn total(count: i64) -> Result<String, askama::Error> {
    flat(text::BADGE_TOTAL_VIEWS, &count.to_string(), COLOR_VALUE)
}

/// A badge that says what is wrong ("u8views | profile not found"), for the places where an image is expected.
pub fn error(message: &str) -> Result<String, askama::Error> {
    flat(text::BADGE_ERROR_LABEL, message, COLOR_ERROR)
}

/// The fill behind the number, the same in `templates/badge/*.svg`, on the site (`--color-counter-value-bg`) and in the logo: scripts/tests checks it.
const COLOR_VALUE: &str = "#3D6BE5";
const COLOR_ERROR: &str = "#E05D44";

/// A two-part flat badge, `label | value`, as wide as its text; `value_color` is a hex color from this module.
fn flat(label: &str, value: &str, value_color: &str) -> Result<String, askama::Error> {
    let label_width = text_width(label) + PADDING;
    let value_width = text_width(value) + PADDING;
    Flat {
        label,
        value,
        value_color,
        label_width,
        value_width,
        width: label_width + value_width,
        label_x: f64::from(label_width) / 2.0 + 1.0,
        value_x: f64::from(label_width) + f64::from(value_width) / 2.0 - 1.0,
    }
    .render()
}

/// Horizontal padding of one part, in pixels.
const PADDING: u32 = 13;
const FONT_SIZE: u32 = 11;

/// Width in pixels of `text` set in Verdana / DejaVu Sans at 11 px. The project ships no fonts, so the advance widths
/// (thousandths of an em) of printable ASCII are tabulated; every other character counts as an average one.
pub fn text_width(text: &str) -> u32 {
    text_width_at(text, FONT_SIZE)
}

/// `text_width` for another font size.
pub fn text_width_at(text: &str, font_size: u32) -> u32 {
    let units: u32 = text.chars().map(advance_width).sum();
    (units * font_size + 500) / 1000
}

fn advance_width(c: char) -> u32 {
    match c {
        ' ' => 352,
        '0'..='9' => 636,
        'a' => 601,
        'b' | 'd' | 'g' | 'p' | 'q' => 623,
        'c' | 's' => 521,
        'e' => 596,
        'f' | '/' => 352,
        'h' | 'n' | 'u' => 633,
        'i' | 'l' => 274,
        'j' => 344,
        'k' | 'v' | 'x' | 'y' => 592,
        'm' => 973,
        'o' => 607,
        'r' => 427,
        't' => 394,
        'w' => 818,
        'z' => 525,
        'A' | 'V' | 'X' | 'Z' => 685,
        'B' => 686,
        'C' => 698,
        'D' => 770,
        'E' => 632,
        'F' => 575,
        'G' => 775,
        'H' | 'N' => 750,
        'I' => 421,
        'J' => 455,
        'K' => 693,
        'L' => 557,
        'M' => 843,
        'O' | 'Q' => 787,
        'P' => 603,
        'R' => 695,
        'S' => 684,
        'T' | 'Y' => 616,
        'U' => 732,
        'W' => 989,
        '.' | ',' | ':' | ';' | '!' | '|' => 343,
        '-' | '(' | ')' => 408,
        _ => 600,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts() -> ViewCounts {
        ViewCounts {
            hour: 1,
            day: 12,
            week: 345,
            month: 6789,
            total: 1_234_567,
        }
    }

    #[test]
    fn single_badges_contain_label_and_count() {
        let svg = day(42).unwrap();
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("Views per day"));
        assert!(svg.contains(">42<"));
        assert!(week(7).unwrap().contains("Views per week"));
        assert!(month(8).unwrap().contains("Views per month"));
    }

    /// `(x, width)` of every `<rect>` of the badge and the width of the `<svg>` itself
    fn rects(svg: &str) -> Vec<(u32, u32)> {
        let number = |tag: &str, name: &str| -> Option<u32> {
            let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
            let end = start + tag[start..].find('"')?;
            tag[start..end].parse().ok()
        };
        svg.split("<rect")
            .skip(1)
            .map(|tag| (number(tag, "x").unwrap_or(0), number(tag, "width").unwrap()))
            .collect()
    }

    #[test]
    fn single_badge_text_stays_inside_its_parts() {
        // the dark part must be wider than the label, whichever label it is
        for (svg, label) in [
            (day(1).unwrap(), text::BADGE_VIEWS_PER_DAY),
            (week(1).unwrap(), text::BADGE_VIEWS_PER_WEEK),
            (month(1).unwrap(), text::BADGE_VIEWS_PER_MONTH),
        ] {
            // rects: the clip, the dark part, the blue part
            let parts = rects(&svg);
            assert_eq!(parts.len(), 3, "{label}");
            assert!(
                parts[1].1 >= text_width_at(label, SINGLE_FONT_SIZE) + SINGLE_PADDING,
                "{label} does not fit"
            );
            assert_eq!(parts[0].1, parts[1].1 + parts[2].1, "{label}");
        }
        // a big count widens the blue part
        let small = rects(&month(1).unwrap())[2].1;
        let big = rects(&month(123_456_789).unwrap())[2].1;
        assert!(big > small);
    }

    #[test]
    fn combined_badge_parts_grow_with_the_counts_and_never_overlap() {
        let big = ViewCounts {
            hour: 0,
            day: 1_234_567,
            week: 12_345_678,
            month: 123_456_789,
            total: 1_234_567_890,
        };
        for counts in [counts(), big] {
            let svg = all(counts).unwrap();
            let rects = rects(&svg);
            assert_eq!(rects.len(), 12);
            let mut end = 0;
            for badge in rects.chunks(3) {
                let (clip_x, clip_width) = badge[0];
                assert!(clip_x >= end, "overlap");
                // the dark and the blue part fill the clip exactly
                assert_eq!(badge[1], (clip_x, badge[1].1));
                assert_eq!(badge[1].0 + badge[1].1, badge[2].0);
                assert_eq!(badge[2].0 + badge[2].1, clip_x + clip_width);
                end = clip_x + clip_width;
            }
            assert!(svg.contains(&format!("<svg width=\"{end}\"")));
        }
        let wide = |c| {
            all(c)
                .unwrap()
                .split('"')
                .nth(1)
                .unwrap()
                .parse::<u32>()
                .unwrap()
        };
        assert!(wide(big) > wide(counts()));
    }

    #[test]
    fn combined_badge_contains_all_four_counts() {
        let svg = all(counts()).unwrap();
        for expected in [">12<", ">345<", ">6789<", ">1234567<", "per week", "total"] {
            assert!(svg.contains(expected), "missing {expected}");
        }
    }

    #[test]
    fn total_badge_grows_with_the_number() {
        let short = total(1).unwrap();
        let long = total(1_000_000_000).unwrap();
        let width = |svg: &str| -> u32 {
            let start = svg.find("width=\"").unwrap() + 7;
            let end = start + svg[start..].find('"').unwrap();
            svg[start..end].parse().unwrap()
        };
        assert!(width(&long) > width(&short));
        assert!(short.contains("Total views"));
    }

    #[test]
    fn text_is_escaped() {
        let svg = flat("a<b", "\"&\"", COLOR_VALUE).unwrap();
        assert!(!svg.contains("a<b"));
        assert!(svg.contains("a&#60;b") || svg.contains("a&lt;b"));
    }

    #[test]
    fn text_width_is_stable() {
        assert_eq!(text_width(""), 0);
        // 10 digits: 10 * 0.636 em * 11 px = 69.96 px
        assert_eq!(text_width("0123456789"), 70);
    }

    #[test]
    fn error_badge_is_red_and_says_what_is_wrong() {
        let svg = error("profile not found").unwrap();
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("u8views") && svg.contains("profile not found"));
        assert!(svg.contains(COLOR_ERROR));
    }

    #[test]
    fn flat_badge_border_is_drawn_inside_the_image() {
        // a CSS border on the `<svg>` lies outside its width and height: an `<img>` cuts it off on the right and at the bottom
        for svg in [
            total(1).unwrap(),
            total(1_234_567).unwrap(),
            error("profile not found").unwrap(),
        ] {
            assert!(!svg.contains("style="));
            let width = rects(&svg)[0].1;
            assert!(svg.contains(&format!(
                r#"width="{width}" height="20" viewBox="0 0 {width} 20""#
            )));
            // a 1 px line around x = 0.5 and x = width - 0.5 stays within 0..width
            let border = format!(
                r#"<rect x=".5" y=".5" width="{}" height="19" rx="3.5" fill="none" stroke="#,
                width - 1
            );
            assert!(svg.contains(&border), "{svg}");
        }
    }

    #[test]
    fn pixel_is_one_by_one() {
        let svg = pixel().unwrap();
        assert!(svg.contains("width=\"1\" height=\"1\""));
    }
}
