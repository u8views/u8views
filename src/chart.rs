//! Server-side SVG bar charts (docs/decisions.md, "Front end"): no JavaScript, no external library. The SVG is inlined into the page, so its
//! colors come from the page's CSS (`frontend/css/components/chart.css`, classes `c-chart*`) and follow the light/dark theme. Every number
//! written into the markup is computed here and the only text (the title) is escaped.

use std::fmt::Write;

use time::OffsetDateTime;

use crate::db::views::TimeCount;
use crate::text;

const WIDTH: f64 = 1000.0;
const HEIGHT: f64 = 340.0;
const TOP: f64 = 16.0;
const BOTTOM: f64 = 96.0; // room for the labels turned by 45 degrees
const RIGHT: f64 = 40.0; // the value axis is on the right, as in the u8views design
const LEFT: f64 = 64.0;
const DAY_SECONDS: i64 = 86_400;

/// Sums an hourly series into UTC days (`views/stats.json` has a point per hour; a month of hours is too dense to draw).
pub fn sum_per_day(points: &[TimeCount]) -> Vec<TimeCount> {
    let mut days: Vec<TimeCount> = Vec::new();
    for point in points {
        let day = point.time - point.time.rem_euclid(DAY_SECONDS);
        match days.last_mut() {
            Some(last) if last.time == day => last.count += point.count,
            _ => days.push(TimeCount {
                time: day,
                count: point.count,
            }),
        }
    }
    days
}

/// A step of 1, 2 or 5 times a power of ten, so that about four grid lines cover `max`.
fn nice_step(max: i64) -> i64 {
    let rough = (max as f64 / 4.0).max(1.0);
    let magnitude = 10f64.powf(rough.log10().floor());
    let fraction = rough / magnitude;
    let nice = if fraction <= 1.0 {
        1.0
    } else if fraction <= 2.0 {
        2.0
    } else if fraction <= 5.0 {
        5.0
    } else {
        10.0
    };
    (nice * magnitude) as i64
}

/// A label of the value axis. The margin fits five digits, so an axis that reaches 100 000 is written in thousands and
/// millions (`50k`, `100k`, `2.5M`). Nothing is rounded: the steps of such an axis are round (`nice_step`), and the exact
/// count of a point is in its hover text.
fn axis_label(value: i64, top_value: i64) -> String {
    if top_value < 100_000 || value < 1_000 {
        return value.to_string();
    }
    if value < 1_000_000 {
        return format!("{}k", value / 1_000);
    }
    match (value / 1_000_000, value % 1_000_000 / 100_000) {
        (millions, 0) => format!("{millions}M"),
        (millions, tenths) => format!("{millions}.{tenths}M"),
    }
}

/// What one point of a series is: a day (`December 05`) or a calendar month (`Dec 2026`). Decides the labels and the id of the gradient of an area chart (two
/// area charts on one page must not share an id).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Day,
    Month,
}

impl Step {
    fn label(self, time: i64) -> String {
        let Ok(date) = OffsetDateTime::from_unix_timestamp(time) else {
            return String::new();
        };
        match self {
            Self::Day => format!("{} {:02}", date.month(), date.day()),
            Self::Month => format!(
                "{} {}",
                text::MONTHS_SHORT[date.month() as usize - 1],
                date.year()
            ),
        }
    }

    fn gradient_id(self) -> &'static str {
        match self {
            Self::Day => "chart-fill-day",
            Self::Month => "chart-fill-month",
        }
    }
}

/// A smooth line through the points that never leaves the range of the data (monotone cubic, Fritsch-Carlson), as an
/// SVG path.
fn smooth_path(points: &[(f64, f64)]) -> String {
    let n = points.len();
    let mut path = String::new();
    if n == 0 {
        return path;
    }
    let _ = write!(path, "M{:.1},{:.1}", points[0].0, points[0].1);
    if n == 1 {
        return path;
    }
    let delta: Vec<f64> = points
        .windows(2)
        .map(|w| (w[1].1 - w[0].1) / (w[1].0 - w[0].0))
        .collect();
    let mut tangent = vec![0.0; n];
    tangent[0] = delta[0];
    tangent[n - 1] = delta[n - 2];
    for i in 1..n - 1 {
        tangent[i] = if delta[i - 1] * delta[i] <= 0.0 {
            0.0
        } else {
            (delta[i - 1] + delta[i]) / 2.0
        };
    }
    for i in 0..n - 1 {
        if delta[i] == 0.0 {
            tangent[i] = 0.0;
            tangent[i + 1] = 0.0;
            continue;
        }
        let a = tangent[i] / delta[i];
        let b = tangent[i + 1] / delta[i];
        let h = a.hypot(b);
        if h > 3.0 {
            tangent[i] = 3.0 * a / h * delta[i];
            tangent[i + 1] = 3.0 * b / h * delta[i];
        }
    }
    for i in 0..n - 1 {
        let dx = (points[i + 1].0 - points[i].0) / 3.0;
        let _ = write!(
            path,
            " C{:.1},{:.1} {:.1},{:.1} {:.1},{:.1}",
            points[i].0 + dx,
            points[i].1 + tangent[i] * dx,
            points[i + 1].0 - dx,
            points[i + 1].1 - tangent[i + 1] * dx,
            points[i + 1].0,
            points[i + 1].1,
        );
    }
    path
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Bars,
    Area,
}

/// One bar per point (a day). `title` names the chart for assistive technology; hovering a bar shows `dd.mm: count`.
pub fn bar_chart(points: &[TimeCount], title: &str) -> String {
    draw(points, title, Kind::Bars, Step::Day)
}

/// Bars for calendar months: `time` is the Unix time of the first day of the month (UTC).
pub fn month_bar_chart(points: &[TimeCount], title: &str) -> String {
    draw(points, title, Kind::Bars, Step::Month)
}

/// A line for calendar months, as `month_bar_chart` takes them.
pub fn month_area_chart(points: &[TimeCount], title: &str) -> String {
    draw(points, title, Kind::Area, Step::Month)
}

/// The same series as a filled line (the views chart); every point has a dot with the same hover text.
pub fn area_chart(points: &[TimeCount], title: &str) -> String {
    draw(points, title, Kind::Area, Step::Day)
}

fn draw(points: &[TimeCount], title: &str, kind: Kind, step_kind: Step) -> String {
    let max = points.iter().map(|p| p.count).max().unwrap_or(0).max(1);
    let step = nice_step(max);
    let top_value = ((max + step - 1) / step) * step;
    let plot_width = WIDTH - LEFT - RIGHT;
    let plot_height = HEIGHT - TOP - BOTTOM;
    let y = |value: i64| TOP + plot_height * (1.0 - value as f64 / top_value as f64);

    let mut svg = String::new();
    let title = escape(title);
    let _ = write!(
        svg,
        "<svg class=\"c-chart\" viewBox=\"0 0 {WIDTH} {HEIGHT}\" role=\"img\" aria-label=\"{title}\" \
         preserveAspectRatio=\"xMidYMid meet\"><title>{title}</title>"
    );

    let mut value = 0;
    while value <= top_value {
        let line = y(value);
        let _ = write!(
            svg,
            "<line class=\"c-chart__grid\" x1=\"{LEFT}\" x2=\"{}\" y1=\"{line:.1}\" y2=\"{line:.1}\"/>\
             <text class=\"c-chart__label\" x=\"{}\" y=\"{:.1}\">{}</text>",
            WIDTH - RIGHT,
            WIDTH - RIGHT + 6.0,
            line + 4.0,
            axis_label(value, top_value),
        );
        value += step;
    }

    let count = points.len().max(1) as f64;
    let label_every = points.len().div_ceil(45).max(1);
    let label_at = |svg: &mut String, index: usize, x: f64, label: &str| {
        if index.is_multiple_of(label_every) {
            let _ = write!(
                svg,
                "<text class=\"c-chart__label c-chart__label--x\" transform=\"translate({x:.1},{:.1}) rotate(-45)\">{label}</text>",
                y(0) + 18.0,
            );
        }
    };
    if kind == Kind::Area {
        // the line runs from the first point to the last, edge to edge
        let step_x = if points.len() > 1 {
            plot_width / (points.len() - 1) as f64
        } else {
            0.0
        };
        let first = if points.len() > 1 {
            LEFT
        } else {
            LEFT + plot_width / 2.0
        };
        let xy: Vec<(f64, f64)> = points
            .iter()
            .enumerate()
            .map(|(index, point)| (first + step_x * index as f64, y(point.count)))
            .collect();
        if let (Some(start), Some(end)) = (xy.first(), xy.last()) {
            let line = smooth_path(&xy);
            let gradient = step_kind.gradient_id();
            let _ = write!(
                svg,
                "<defs><linearGradient id=\"{gradient}\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">\
                 <stop offset=\"0\" class=\"c-chart__stop c-chart__stop--top\"/>\
                 <stop offset=\"1\" class=\"c-chart__stop c-chart__stop--bottom\"/></linearGradient></defs>\
                 <path class=\"c-chart__area\" fill=\"url(#{gradient})\" d=\"{line} L{:.1},{:.1} L{:.1},{:.1} Z\"/>\
                 <path class=\"c-chart__line\" d=\"{line}\"/>",
                end.0,
                y(0),
                start.0,
                y(0),
            );
        }
        for (index, (point, (x, cy))) in points.iter().zip(&xy).enumerate() {
            let label = step_kind.label(point.time);
            let _ = write!(
                svg,
                "<circle class=\"c-chart__dot\" cx=\"{x:.1}\" cy=\"{cy:.1}\" r=\"6\"><title>{label}: {}</title></circle>",
                point.count,
            );
            label_at(&mut svg, index, *x, &label);
        }
    } else {
        let slot = plot_width / count;
        let bar_width = (slot * 0.2).clamp(3.0, 24.0).min(slot);
        for (index, point) in points.iter().enumerate() {
            let center = LEFT + slot * index as f64 + slot / 2.0;
            let label = step_kind.label(point.time);
            if point.count > 0 {
                let top = y(point.count);
                let _ = write!(
                    svg,
                    "<rect class=\"c-chart__bar\" x=\"{:.1}\" y=\"{top:.1}\" width=\"{bar_width:.1}\" height=\"{:.1}\" rx=\"2\">\
                     <title>{label}: {}</title></rect>",
                    center - bar_width / 2.0,
                    y(0) - top,
                    point.count,
                );
            }
            label_at(&mut svg, index, center, &label);
        }
    }
    svg.push_str("</svg>");
    svg
}

/// One row of the table that stands under a chart: the same label and number as the hover text of a point, for those who cannot
/// hover (a keyboard, a phone, a screen reader).
pub struct Row {
    pub label: String,
    pub count: i64,
}

/// The table of a daily series, the newest day first.
pub fn day_rows(points: &[TimeCount]) -> Vec<Row> {
    rows(points, Step::Day)
}

/// The table of a series of calendar months, the newest month first.
pub fn month_rows(points: &[TimeCount]) -> Vec<Row> {
    rows(points, Step::Month)
}

fn rows(points: &[TimeCount], step: Step) -> Vec<Row> {
    points
        .iter()
        .rev()
        .map(|point| Row {
            label: step.label(point.time),
            count: point.count,
        })
        .collect()
}

/// One row of the table of the heatmap: an hour of the day and its number for every weekday, Monday first.
pub struct HourRow {
    pub label: String,
    pub counts: [i64; 7],
}

/// The table of the heatmap. Hours are the rows and weekdays the columns, so that it fits a phone.
pub fn hour_rows(cells: &[[i64; 24]; 7]) -> Vec<HourRow> {
    (0..24)
        .map(|hour| HourRow {
            label: format!("{hour:02}:00"),
            counts: cells.map(|day| day[hour]),
        })
        .collect()
}

/// Views by weekday and hour of day: a grid of 7 rows (Monday first) and 24 columns, every cell shaded in one of four levels
/// by its share of the busiest cell (`c-chart__cell--1` .. `--4`; no level: nothing). Hovering a cell shows `Mon 14:00: 123`.
/// `weekdays` are the row labels, `unit` follows the hour in the hover text.
pub fn heatmap(cells: &[[i64; 24]; 7], title: &str, weekdays: &[&str; 7], unit: &str) -> String {
    const LEFT_MARGIN: f64 = 56.0;
    const ROW: f64 = 28.0;
    const GAP: f64 = 3.0;
    const AXIS: f64 = 24.0;
    let width = WIDTH - LEFT_MARGIN - 8.0;
    let cell_width = width / 24.0;
    let height = ROW * 7.0 + AXIS;
    let max = cells.iter().flatten().copied().max().unwrap_or(0);
    let title = escape(title);
    let mut svg = String::new();
    let _ = write!(
        svg,
        "<svg class=\"c-chart\" viewBox=\"0 0 {WIDTH} {height}\" role=\"img\" aria-label=\"{title}\" \
         preserveAspectRatio=\"xMidYMid meet\"><title>{title}</title>"
    );
    for (row, (weekday, hours)) in weekdays.iter().zip(cells).enumerate() {
        let top = ROW * row as f64;
        let _ = write!(
            svg,
            "<text class=\"c-chart__label c-chart__label--row\" x=\"{:.1}\" y=\"{:.1}\">{}</text>",
            LEFT_MARGIN - 10.0,
            top + ROW / 2.0 + 4.0,
            escape(weekday),
        );
        for (hour, &views) in hours.iter().enumerate() {
            let level = match (views, max) {
                (0, _) | (_, 0) => String::new(),
                _ => format!(
                    " c-chart__cell--{}",
                    ((views * 4 + max - 1) / max).clamp(1, 4)
                ),
            };
            let _ = write!(
                svg,
                "<rect class=\"c-chart__cell{level}\" x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"3\">\
                 <title>{} {hour:02}:00 {}: {views}</title></rect>",
                LEFT_MARGIN + cell_width * hour as f64,
                top,
                cell_width - GAP,
                ROW - GAP,
                escape(weekday),
                escape(unit),
            );
        }
    }
    for hour in (0..24).step_by(3) {
        let _ = write!(
            svg,
            "<text class=\"c-chart__label c-chart__label--mid\" x=\"{:.1}\" y=\"{:.1}\">{hour:02}</text>",
            LEFT_MARGIN + cell_width * hour as f64 + (cell_width - GAP) / 2.0,
            ROW * 7.0 + 16.0,
        );
    }
    svg.push_str("</svg>");
    svg
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(counts: &[i64]) -> Vec<TimeCount> {
        counts
            .iter()
            .enumerate()
            .map(|(day, &count)| TimeCount {
                time: 1_767_225_600 + day as i64 * DAY_SECONDS, // 2026-01-01 UTC
                count,
            })
            .collect()
    }

    #[test]
    fn draws_a_bar_for_every_non_empty_day() {
        let svg = bar_chart(&series(&[0, 3, 0, 5]), "Registrations");
        assert_eq!(svg.matches("class=\"c-chart__bar\"").count(), 2);
        assert!(svg.contains("January 02: 3"));
        assert!(svg.contains("January 04: 5"));
        assert!(svg.starts_with("<svg") && svg.ends_with("</svg>"));
    }

    #[test]
    fn the_area_chart_has_one_dot_per_point_and_a_closed_area() {
        let svg = area_chart(&series(&[0, 3, 5]), "Views");
        assert_eq!(svg.matches("class=\"c-chart__dot\"").count(), 3);
        assert!(svg.contains("c-chart__area") && svg.contains("c-chart__line"));
        assert!(svg.contains("January 03: 5"));
        assert!(svg.contains("fill=\"url(#chart-fill-day)\"") && svg.contains(" C"));
        assert!(!svg.contains("c-chart__bar"));
        // an empty series still draws the axis and no path
        let empty = area_chart(&[], "Views");
        assert!(empty.contains("c-chart__grid") && !empty.contains("c-chart__area"));
    }

    #[test]
    fn an_empty_or_all_zero_series_still_draws_the_axis() {
        for points in [Vec::new(), series(&[0, 0, 0])] {
            let svg = bar_chart(&points, "Empty");
            assert_eq!(svg.matches("c-chart__bar").count(), 0);
            assert!(svg.contains("c-chart__grid"));
        }
    }

    #[test]
    fn the_axis_covers_the_largest_value_with_round_steps() {
        assert_eq!(nice_step(1), 1);
        assert_eq!(nice_step(9), 5);
        assert_eq!(nice_step(40), 10);
        assert_eq!(nice_step(950), 500);
        let svg = bar_chart(&series(&[7]), "x");
        // step 2, top 8: the labels 0, 2, 4, 6, 8
        assert!(svg.contains(">8</text>") && !svg.contains(">10</text>"));
    }

    #[test]
    fn a_large_axis_is_written_in_thousands_and_millions() {
        let labels = |max: i64| -> Vec<String> {
            let step = nice_step(max);
            let top = ((max + step - 1) / step) * step;
            (0..=top / step)
                .map(|i| axis_label(i * step, top))
                .collect()
        };
        assert_eq!(labels(80_000), ["0", "20000", "40000", "60000", "80000"]);
        assert_eq!(labels(81_000), ["0", "50k", "100k"]);
        assert_eq!(labels(900_000), ["0", "500k", "1M"]);
        assert_eq!(labels(1_100_000), ["0", "500k", "1M", "1.5M"]);
        assert_eq!(labels(2_356_414), ["0", "1M", "2M", "3M"]);
        assert_eq!(axis_label(2_500_000, 2_500_000), "2.5M");
        // no axis up to ten million needs a longer label than fits, or a rounded one
        for max in (1..10_000_000).step_by(9_973) {
            let step = nice_step(max);
            assert!(labels(max).iter().all(|l| l.len() <= 5), "{max}");
            assert!(max < 100_000 || step % 10_000 == 0, "{max}");
        }
        // the hover text keeps the exact count
        let svg = month_bar_chart(&series(&[2_356_414]), "Views");
        assert!(svg.contains(": 2356414<") && !svg.contains(">2000000</text>"));
    }

    #[test]
    fn the_title_is_escaped_and_nothing_is_inline_styled() {
        let svg = bar_chart(&series(&[1]), "<b>&\"</b>");
        assert!(!svg.contains("<b>"));
        assert!(svg.contains("&lt;b&gt;&amp;&quot;&lt;/b&gt;"));
        assert!(!svg.contains("style="));
    }

    #[test]
    fn hours_are_summed_into_utc_days() {
        let hours = [
            TimeCount {
                time: 86_400,
                count: 1,
            },
            TimeCount {
                time: 86_400 + 3_600,
                count: 2,
            },
            TimeCount {
                time: 172_800,
                count: 4,
            },
        ];
        let days = sum_per_day(&hours);
        assert_eq!(days.len(), 2);
        assert_eq!((days[0].time, days[0].count), (86_400, 3));
        assert_eq!((days[1].time, days[1].count), (172_800, 4));
    }

    #[test]
    fn month_charts_are_labeled_with_the_month_and_keep_their_own_gradient() {
        // 2026-01-01 and 2026-02-01 UTC
        let months = [
            TimeCount {
                time: 1_767_225_600,
                count: 4,
            },
            TimeCount {
                time: 1_769_904_000,
                count: 9,
            },
        ];
        let bars = month_bar_chart(&months, "Views");
        assert!(bars.contains("Jan 2026: 4") && bars.contains("Feb 2026: 9"));
        let area = month_area_chart(&months, "Profiles");
        assert!(area.contains("url(#chart-fill-month)"));
        assert!(!area_chart(&series(&[1, 2]), "x").contains("chart-fill-month"));
    }

    #[test]
    fn the_tables_have_the_labels_and_numbers_of_the_charts() {
        let points = series(&[0, 3, 5]);
        let svg = area_chart(&points, "Views");
        let rows = day_rows(&points);
        let labels: Vec<&str> = rows.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(labels, ["January 03", "January 02", "January 01"]);
        for row in &rows {
            assert!(svg.contains(&format!(">{}: {}<", row.label, row.count)));
        }
        assert_eq!(month_rows(&points[..1])[0].label, "Jan 2026");
        assert!(day_rows(&[]).is_empty());

        let mut cells = [[0; 24]; 7];
        cells[0][9] = 100;
        cells[6][9] = 7;
        let hours = hour_rows(&cells);
        assert_eq!(hours.len(), 24);
        assert_eq!(hours[9].label, "09:00");
        assert_eq!(hours[9].counts, [100, 0, 0, 0, 0, 0, 7]);
    }

    #[test]
    fn the_heatmap_shades_cells_by_their_share_of_the_busiest_one() {
        let mut cells = [[0; 24]; 7];
        cells[0][9] = 100;
        cells[0][10] = 60;
        cells[2][14] = 30;
        cells[6][23] = 1;
        let days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        let svg = heatmap(&cells, "Views by hour", &days, "UTC");
        assert_eq!(svg.matches("<rect").count(), 7 * 24);
        assert!(svg.contains("c-chart__cell c-chart__cell--4\" "));
        assert!(svg.contains("Mon 09:00 UTC: 100"));
        // 60 of 100 is the third quarter, 30 the second, 1 the first; an empty cell has no level
        assert!(svg.contains("c-chart__cell--3") && svg.contains("c-chart__cell--2"));
        assert!(svg.contains("c-chart__cell--1"));
        assert_eq!(svg.matches("c-chart__cell--").count(), 4);
        assert!(svg.contains("Sun 23:00 UTC: 1"));
        assert!(!svg.contains("style="));
        // nothing counted yet: no cell is shaded
        let empty = heatmap(&[[0; 24]; 7], "Views by hour", &days, "UTC");
        assert!(!empty.contains("c-chart__cell--"));
    }
}
