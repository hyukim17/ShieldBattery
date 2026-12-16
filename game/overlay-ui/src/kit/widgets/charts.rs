//! The plots and bars that turn a stream of numbers into something readable at a glance.

use std::ops::Range;
use std::sync::Arc;

use egui::{
    Color32, Galley, Id, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
    pos2, vec2,
};

use crate::colors::{BLUE10, GREY_BLUE40, GREY_BLUE80};
use crate::kit::text::{self, BodyWeight};
use crate::kit::theme;
use crate::kit::widgets::tooltip;

/// Size of the numbers a plot writes on its axes, and of a hover card's time. Numbers are set
/// larger than the plot's words (its legend, notes and the names in its hover card): they are what
/// a glance at a plot reads.
const MARK_SIZE: f32 = 13.0;
/// Size of a hover card's readings.
const READING_SIZE: f32 = 14.0;
/// Width kept to the left of a plot for its value axis, as wide as its widest mark at
/// [`MARK_SIZE`].
const Y_AXIS_WIDTH: f32 = 42.0;
/// Height kept under a plot for its time axis, a mark at [`MARK_SIZE`] under a small gap.
const X_AXIS_HEIGHT: f32 = 18.0;
/// Height kept above a plot for its legend, which sits outside the plot so it can never land on
/// the data it is naming.
const LEGEND_HEIGHT: f32 = 16.0;
/// Height kept above a plot with no legend, for the top of the value axis's highest label.
const NO_LEGEND_HEIGHT: f32 = theme::SPACE_SM;
/// Width of the color swatch opening each of the legend's names.
const LEGEND_SWATCH_WIDTH: f32 = 10.0;
/// Height of a lead's triangle swatch (see [`Swatch`]), in the legend and the hover card.
const LEGEND_TRIANGLE_HEIGHT: f32 = 7.0;
/// Thickness of a plotted line.
const LINE_WIDTH: f32 = 1.5;
/// Thickness of the one line the pointer is nearest, which is how a plot of five says which of them
/// the readings beside the pointer are being read off.
const LINE_WIDTH_NEAR: f32 = 2.5;
/// The line dropped through the sample the pointer is nearest. A shade stronger than the grid it
/// crosses, because it has to be followed from the axis to the dots without being mistaken for one
/// more gridline.
const CROSSHAIR: Color32 = theme::alpha(GREY_BLUE80, 0.32);
/// Radius of the dot marking where a series sits at the crosshair, and of the nearest one.
const SAMPLE_DOT: f32 = 2.5;
const SAMPLE_DOT_NEAR: f32 = 3.5;
/// Width of the color swatch that opens a row of the hover card, matching the legend's.
const SWATCH: Vec2 = vec2(12.0, 2.0);
/// Gap between a hover row's label and its value, which is the least they may ever come to.
const HOVER_VALUE_GAP: f32 = theme::SPACE_LG;
/// Height of a progress bar.
const PROGRESS_HEIGHT: f32 = 6.0;
/// Height of a two-sided share bar, which has to carry a label-sized gap between its halves.
const SHARE_HEIGHT: f32 = 10.0;

/// How far a lead axis runs either side of even at least: further, by whole units, as far as the
/// lead plotted goes.
const LEAD_LEAST: f32 = 1.0;

/// How many times over one unit of a lead ([`ValueAxis::Lead`]) multiplies the leader's odds of
/// winning: a lead of 1 is a 60% chance, about what a pawn up is in a chess evaluation of human
/// games (Lichess's reads 59%).
pub const LEAD_UNIT_ODDS: f32 = 1.5;

/// What a plot's value axis runs over.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum ValueAxis {
    /// From zero to a round number at or above the highest value plotted.
    Counts,
    /// From 0% to 100%, for values that are chances. Fixed rather than fitted to the values: the
    /// axis's middle line is then 50%, which is the one reading a chance is told apart by, and a
    /// scale that moved with the peak would move it.
    Percent,
    /// Evenly either side of 0, for one side's lead over another, each unit [`LEAD_UNIT_ODDS`]
    /// times the leader's odds of winning: the whole unit at or above the largest lead plotted, at
    /// least [`LEAD_LEAST`], so however far a game swings the plot shows all of it. Symmetric for
    /// the reason a chance's axis is fixed: the middle line is then the even point.
    Lead,
}

impl ValueAxis {
    /// The value at the top of the axis, for a plot whose largest value, either side of 0, is
    /// `peak`.
    fn top(self, peak: f32) -> f32 {
        match self {
            ValueAxis::Counts => nice_ceiling(peak),
            ValueAxis::Percent => 100.0,
            ValueAxis::Lead => peak.ceil().max(LEAD_LEAST),
        }
    }

    /// The value at the bottom of the axis, for a plot whose largest value is `peak`.
    fn bottom(self, peak: f32) -> f32 {
        match self {
            ValueAxis::Counts | ValueAxis::Percent => 0.0,
            ValueAxis::Lead => -self.top(peak),
        }
    }

    /// How a value on this axis is written at the axis's marks.
    fn label(self, value: f32) -> String {
        match self {
            ValueAxis::Counts => short_number(value),
            ValueAxis::Percent => format!("{value:.0}%"),
            ValueAxis::Lead => format!("{value:.0}"),
        }
    }

    /// How a value read off a plot is written in the hover card. A chance is written no nearer
    /// certain than 1% or 99%: the curves a chance comes from only approach either end, so 0% or
    /// 100% would claim a certainty no reading has. A lead is written as its size, the card naming
    /// whose it is, and then the leader's chance of winning in parentheses, which is never under
    /// 50% and for the same reason never over 99%. The line is still drawn where the value is.
    fn reading(self, value: f32) -> String {
        match self {
            ValueAxis::Counts => short_number(value),
            ValueAxis::Percent => format!("{:.0}%", value.clamp(1.0, 99.0)),
            ValueAxis::Lead => {
                // From the odds against the leader, which only shrink toward 0: the odds for
                // overflow an f32 past a lead of about 219, and would read NaN.
                let chance = 100.0 / (1.0 + LEAD_UNIT_ODDS.powf(-value.abs()));
                format!("{:.1} ({:.0}%)", value.abs(), chance.min(99.0))
            }
        }
    }
}

/// What a plot's time axis runs over.
#[derive(Copy, Clone, PartialEq, Debug)]
pub struct TimeAxis {
    /// The game time the samples cover, in seconds. The axis is labeled from it, because a plot of
    /// the last nine minutes and a plot of a whole game look identical without it.
    pub span_secs: u32,
    /// How far past the one before it the last sample was taken, as a share of the spacing between
    /// the others: 1 for samples evenly spaced to the end. A series read at fixed steps of game time
    /// reaches the present part of a step after its last regular sample, and drawing that one a
    /// whole step on would put every other sample, and the time a pointer reads off it, early.
    pub last_step: f32,
}

impl TimeAxis {
    /// An axis over `span_secs` of samples evenly spaced to the end.
    pub fn evenly_spaced(span_secs: u32) -> TimeAxis {
        TimeAxis {
            span_secs,
            last_step: 1.0,
        }
    }
}

/// One line on a plot.
pub struct Series<'a> {
    pub label: &'a str,
    pub color: Color32,
    /// Evenly spaced samples, oldest first, except that the last may come less than a step after
    /// the one before it ([`TimeAxis::last_step`]). A NaN is a moment the series has no value for:
    /// the line breaks there, and the hover card leaves it out, rather than either inventing a value.
    pub values: &'a [f32],
    /// Whether the area under the line is washed in the series color: down to the bottom of the
    /// plot, or for a lead to zero, in the color of whichever side the line is on.
    pub filled: bool,
    /// For a series that is one side's lead over another, the other side, named and colored as it
    /// is everywhere else: below zero the line is theirs, drawn in their color, and the hover card
    /// names them with the size of their lead.
    pub below: Option<(&'a str, Color32)>,
}

impl Series<'_> {
    /// Whose the line is where it reads `value`: its name, its color, and what opens its name in
    /// the legend and the hover card.
    fn owner(&self, value: f32) -> (&str, Color32, Swatch) {
        match self.below {
            None => (self.label, self.color, Swatch::Bar),
            Some((label, color)) if value < 0.0 => (label, color, Swatch::Down),
            Some(_) => (self.label, self.color, Swatch::Up),
        }
    }
}

/// What opens a name in the legend and the hover card: a bar for a line of its own, or, for a
/// lead's two sides, a triangle pointing the way the line goes when that side is ahead, which says
/// whose half of the plot is whose without leaning on their two colors alone.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Swatch {
    Bar,
    Up,
    Down,
}

impl Swatch {
    /// Draws this swatch to fill `rect`, a bar through its middle or a triangle filling it.
    fn paint(self, painter: &egui::Painter, rect: Rect, color: Color32) {
        let points = match self {
            Swatch::Bar => {
                let bar = Rect::from_center_size(rect.center(), vec2(rect.width(), 3.0));
                painter.rect_filled(bar, 0, color);
                return;
            }
            Swatch::Up => vec![rect.center_top(), rect.right_bottom(), rect.left_bottom()],
            Swatch::Down => vec![rect.left_top(), rect.right_top(), rect.center_bottom()],
        };
        painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    }
}

/// A multi-series line chart with a value axis, a time axis and a legend.
///
/// While the pointer rests over the plot it is read rather than glanced at, so the plot drops a
/// crosshair through the sample nearest the pointer, marks every series where it crosses, and hangs
/// a card off the pointer listing what each of them is worth there. A host that forwards no pointer
/// gets none of that and the same plot as ever.
///
/// A stretch of time no series has a value for is washed over and, given a `blank_label`, labeled
/// with it, so an empty stretch reads as one on purpose rather than as a plot that failed to draw.
pub fn line_plot(
    ui: &mut Ui,
    series: &[Series<'_>],
    size: Vec2,
    time: TimeAxis,
    axis: ValueAxis,
    blank_label: Option<&str>,
) -> Response {
    draw_line_plot(ui, series, size, time, axis, blank_label, None).response
}

/// What a clickable plot reported back.
pub struct PlotResponse {
    pub response: Response,
    /// How far into the span the sample the pointer clicked on was taken, in seconds: the same time
    /// the hover card was showing, so a click lands on exactly what was being read.
    pub clicked_secs: Option<u32>,
}

/// The same plot, taking a click anywhere along it as a pick of the time under the pointer.
///
/// `click_hint` closes the hover card, saying what the click does: a plot that only looks like a
/// chart gives nobody a reason to try clicking it.
pub fn line_plot_clickable(
    ui: &mut Ui,
    series: &[Series<'_>],
    size: Vec2,
    time: TimeAxis,
    axis: ValueAxis,
    blank_label: Option<&str>,
    click_hint: &str,
) -> PlotResponse {
    draw_line_plot(ui, series, size, time, axis, blank_label, Some(click_hint))
}

fn draw_line_plot(
    ui: &mut Ui,
    series: &[Series<'_>],
    size: Vec2,
    time: TimeAxis,
    axis: ValueAxis,
    blank_label: Option<&str>,
    click_hint: Option<&str>,
) -> PlotResponse {
    let TimeAxis {
        span_secs,
        last_step,
    } = time;
    let sense = match click_hint {
        Some(_) => Sense::click(),
        None => Sense::hover(),
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    // A legend too long for its row is left off rather than run past the plot's edge or wrapped
    // into the plot's height: the hover card names every line, and the panels around the plot name
    // every player in the same colors.
    let legend = legend_entries(ui, series)
        .filter(|entries| legend_width(entries) <= rect.width() - Y_AXIS_WIDTH);
    let legend_height = match legend {
        Some(_) => LEGEND_HEIGHT,
        None => NO_LEGEND_HEIGHT,
    };
    let plot = Rect::from_min_max(
        pos2(rect.left() + Y_AXIS_WIDTH, rect.top() + legend_height),
        pos2(rect.right(), rect.bottom() - X_AXIS_HEIGHT),
    );
    if !ui.is_rect_visible(rect) || !plot.is_positive() {
        return PlotResponse {
            response,
            clicked_secs: None,
        };
    }

    let painter = ui.painter();
    painter.rect_filled(
        plot,
        theme::radius(theme::RADIUS_TIGHT),
        theme::alpha(BLUE10, 0.55),
    );
    painter.add(Shape::rect_stroke(
        plot,
        theme::radius(theme::RADIUS_TIGHT),
        Stroke::new(theme::HAIRLINE, theme::TIER0_STROKE),
        StrokeKind::Inside,
    ));

    let peak = series
        .iter()
        .flat_map(|line| line.values.iter().map(|value| value.abs()))
        .fold(0.0f32, f32::max);
    let top_value = axis.top(peak);
    let bottom_value = axis.bottom(peak);
    let label_spec = text::numeral(MARK_SIZE).with_color(theme::TEXT_DIM);
    for (fraction, value) in [
        (0.0f32, top_value),
        (0.5, (top_value + bottom_value) * 0.5),
        (1.0, bottom_value),
    ] {
        let y = plot.top() + plot.height() * fraction;
        if fraction > 0.0 && fraction < 1.0 {
            painter.add(Shape::line_segment(
                [pos2(plot.left(), y), pos2(plot.right(), y)],
                Stroke::new(theme::HAIRLINE, theme::TIER0_DIVIDER),
            ));
        }
        let galley = label_spec.galley(ui, &axis.label(value));
        ui.painter().galley(
            pos2(
                plot.left() - theme::SPACE_SM - galley.size().x,
                y - galley.size().y * 0.5,
            ),
            galley,
            theme::TEXT_DIM,
        );
    }

    let count = series
        .iter()
        .map(|line| line.values.len())
        .max()
        .unwrap_or(0);
    for span in blank_spans(series, count) {
        let left = sample_x(plot, sample_fraction(span.start, count, last_step));
        let right = sample_x(
            plot,
            sample_fraction(span.end.min(count - 1), count, last_step),
        );
        let band = Rect::from_min_max(pos2(left, plot.top()), pos2(right, plot.bottom()));
        ui.painter()
            .rect_filled(band, 0, theme::alpha(GREY_BLUE40, 0.35));
        if let Some(label) = blank_label {
            let galley = text::body(11.0, BodyWeight::Regular)
                .with_color(theme::TEXT_DIM)
                .galley(ui, label);
            // A label wider than its stretch would read as belonging to the lines beside it.
            if galley.size().x + theme::SPACE_MD <= band.width() {
                let at = band.center() - galley.size() * 0.5;
                ui.painter().galley(at, galley, theme::TEXT_DIM);
            }
        }
    }

    let scale = (bottom_value, top_value);
    let hover = hover_state(&response, plot, series, scale, last_step);
    let clicked_secs = hover
        .as_ref()
        .filter(|_| response.clicked())
        .map(|hover| hover.seconds(span_secs));
    if let Some(hover) = &hover {
        ui.painter().add(Shape::line_segment(
            [pos2(hover.x, plot.top()), pos2(hover.x, plot.bottom())],
            Stroke::new(theme::HAIRLINE, CROSSHAIR),
        ));
    }

    // Clipped half a line outside the plot, so a line lying along an edge keeps its whole stroke
    // and nothing is drawn past it.
    let clipped = ui.painter_at(plot.expand(LINE_WIDTH_NEAR * 0.5));
    for (slot, line) in series.iter().enumerate() {
        let width = match hover.as_ref().is_some_and(|hover| hover.is_nearest(slot)) {
            true => LINE_WIDTH_NEAR,
            false => LINE_WIDTH,
        };
        for run in valued_runs(line.values) {
            let values = &line.values[run.clone()];
            let points: Vec<Pos2> = run
                .map(|index| {
                    pos2(
                        sample_x(plot, sample_fraction(index, line.values.len(), last_step)),
                        value_y(plot, line.values[index], scale),
                    )
                })
                .collect();
            if points.len() < 2 {
                continue;
            }
            match line.below {
                Some((_, below_color)) => {
                    // Each piece lies wholly on its side of zero, so the washes never overlap.
                    let zero = value_y(plot, 0.0, scale);
                    for (piece, above) in split_at_zero(&points, values, zero) {
                        let color = if above { line.color } else { below_color };
                        if line.filled {
                            clipped.add(area_under(&piece, zero, color));
                        }
                        clipped.add(Shape::line(piece, Stroke::new(width, color)));
                    }
                }
                None => {
                    if line.filled {
                        clipped.add(area_under(&points, plot.bottom(), line.color));
                    }
                    clipped.add(Shape::line(points, Stroke::new(width, line.color)));
                }
            }
        }
    }

    for (fraction, secs) in [(0.0f32, 0), (0.5, span_secs / 2), (1.0, span_secs)] {
        let galley = label_spec.galley(ui, &mmss(secs));
        let x = plot.left() + plot.width() * fraction;
        let x = crate::kit::clamp_layout(x, plot.left(), plot.right() - galley.size().x);
        ui.painter().galley(
            pos2(x, plot.bottom() + theme::SPACE_XS),
            galley,
            theme::TEXT_DIM,
        );
    }

    let mut legend_right = rect.right();
    for (galley, color, swatch) in legend.into_iter().flatten().rev() {
        let left = legend_right - galley.size().x - LEGEND_SWATCH_WIDTH - theme::SPACE_XS;
        let middle = rect.top() + LEGEND_HEIGHT * 0.5;
        swatch.paint(
            ui.painter(),
            Rect::from_min_size(
                pos2(left, middle - LEGEND_TRIANGLE_HEIGHT * 0.5),
                vec2(LEGEND_SWATCH_WIDTH, LEGEND_TRIANGLE_HEIGHT),
            ),
            color,
        );
        ui.painter().galley(
            pos2(
                left + LEGEND_SWATCH_WIDTH + theme::SPACE_XS,
                middle - galley.size().y * 0.5,
            ),
            galley,
            color,
        );
        legend_right = left - theme::SPACE_MD;
    }

    if let Some(hover) = &hover {
        for (slot, reading) in hover.readings.iter().enumerate() {
            let radius = match hover.nearest == Some(slot) {
                true => SAMPLE_DOT_NEAR,
                false => SAMPLE_DOT,
            };
            ui.painter().circle_filled(
                pos2(hover.x, reading.y),
                radius,
                series[reading.series].owner(reading.value).1,
            );
        }
        hover_card(
            ui,
            response.id.with("hover"),
            hover,
            series,
            span_secs,
            axis,
            click_hint,
        );
    }
    PlotResponse {
        response,
        clicked_secs,
    }
}

/// One series' reading at the crosshair.
struct Reading {
    /// Which series it belongs to.
    series: usize,
    value: f32,
    /// Where the series is drawn at the crosshair.
    y: f32,
}

/// What the pointer is resting on: the sample it is nearest, and every series' reading there.
struct Hover {
    /// How far along the span the sample the crosshair falls on was taken, from 0 at the first to 1
    /// at the last.
    along: f32,
    /// Where the crosshair is dropped.
    x: f32,
    /// Where the pointer is, which is what the card hangs off.
    pointer: Pos2,
    readings: Vec<Reading>,
    /// Which reading the pointer is nearest, as an index into `readings`.
    nearest: Option<usize>,
}

impl Hover {
    /// Whether the series in `slot` is the one the pointer is nearest.
    fn is_nearest(&self, slot: usize) -> bool {
        self.nearest
            .is_some_and(|nearest| self.readings[nearest].series == slot)
    }

    /// How far into the game the crosshair's sample was taken, over samples spanning `span_secs`.
    fn seconds(&self, span_secs: u32) -> u32 {
        (span_secs as f32 * self.along).round() as u32
    }
}

/// Reads the pointer against the plot, or nothing at all when it is elsewhere or there is nothing
/// plotted to read.
fn hover_state(
    response: &Response,
    plot: Rect,
    series: &[Series<'_>],
    scale: (f32, f32),
    last_step: f32,
) -> Option<Hover> {
    let pointer = response.hover_pos().filter(|pos| plot.contains(*pos))?;
    // The samples are spread over the plot by the longest series, since that is the one drawn from
    // edge to edge; a shorter one holds at its last sample rather than reporting a value it has
    // none of.
    let count = series.iter().map(|line| line.values.len()).max()?;
    if count < 2 {
        return None;
    }
    let index = nearest_sample(plot, pointer.x, count, last_step);
    let readings: Vec<Reading> = series
        .iter()
        .enumerate()
        .filter_map(|(slot, line)| {
            let last = line.values.len().checked_sub(1)?;
            let value = *line.values.get(index.min(last))?;
            Some(Reading {
                series: slot,
                value,
                y: sample_y(plot, value, scale),
            })
            .filter(|reading| reading.value.is_finite())
        })
        .collect();
    // A moment no series has a value for still has a time, which is what the card says and what
    // a click there picks.
    let distances: Vec<f32> = readings.iter().map(|reading| reading.y).collect();
    let along = sample_fraction(index, count, last_step);
    Some(Hover {
        along,
        x: sample_x(plot, along),
        pointer,
        nearest: nearest_series(&distances, pointer.y),
        readings,
    })
}

/// Hangs the readings off the pointer: when the sample was taken, then one row per series, biggest
/// first, so the order on the card is the order the lines are stacked on the plot, then what a
/// click does for a plot that takes one.
fn hover_card(
    ui: &Ui,
    id: Id,
    hover: &Hover,
    series: &[Series<'_>],
    span_secs: u32,
    axis: ValueAxis,
    click_hint: Option<&str>,
) {
    let mut rows: Vec<(&Series<'_>, f32, bool)> = hover
        .readings
        .iter()
        .enumerate()
        .map(|(slot, reading)| {
            (
                &series[reading.series],
                reading.value,
                hover.nearest == Some(slot),
            )
        })
        .collect();
    rows.sort_by(|left, right| right.1.total_cmp(&left.1));
    let time = mmss(hover.seconds(span_secs));

    tooltip(ui.ctx(), id, hover.pointer, |ui| {
        let header = text::numeral(MARK_SIZE)
            .with_color(theme::TEXT_DIM)
            .galley(ui, &time);
        let laid: Vec<_> = rows
            .iter()
            .map(|(line, value, nearest)| {
                // Only the line the pointer is nearest is spelled out at full strength: five rows
                // of primary text would be five things shouting, and the one being asked about
                // would be none of them.
                let color = match nearest {
                    true => theme::TEXT_PRIMARY,
                    false => theme::TEXT_SECONDARY,
                };
                let (label, swatch_color, swatch) = line.owner(*value);
                (
                    (swatch_color, swatch),
                    text::body(12.0, BodyWeight::Medium)
                        .with_color(color)
                        .galley(ui, label),
                    text::numeral(READING_SIZE)
                        .with_color(color)
                        .galley(ui, &axis.reading(*value)),
                )
            })
            .collect();
        let labels = laid
            .iter()
            .map(|(_, label, _)| label.size().x)
            .fold(0.0, f32::max);
        let values = laid
            .iter()
            .map(|(_, _, value)| value.size().x)
            .fold(0.0, f32::max);
        let width =
            (SWATCH.x + theme::SPACE_SM + labels + HOVER_VALUE_GAP + values).max(header.size().x);

        ui.spacing_mut().item_spacing = vec2(0.0, theme::SPACE_XS);
        let (rect, _) = ui.allocate_exact_size(vec2(width, header.size().y), Sense::hover());
        let color = theme::TEXT_DIM;
        ui.painter().galley(rect.left_top(), header, color);
        for ((swatch_color, swatch), label, value) in laid {
            let height = label.size().y.max(value.size().y);
            let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            let painter = ui.painter();
            let at = pos2(rect.left() + SWATCH.x * 0.5, rect.center().y);
            match swatch {
                Swatch::Bar => {
                    painter.rect_filled(Rect::from_center_size(at, SWATCH), 0, swatch_color);
                }
                _ => swatch.paint(
                    painter,
                    Rect::from_center_size(at, vec2(SWATCH.x * 0.75, LEGEND_TRIANGLE_HEIGHT)),
                    swatch_color,
                ),
            }
            let left = rect.left() + SWATCH.x + theme::SPACE_SM;
            let middle = rect.center().y;
            painter.galley(
                pos2(left, middle - label.size().y * 0.5),
                label,
                theme::TEXT_SECONDARY,
            );
            painter.galley(
                pos2(rect.right() - value.size().x, middle - value.size().y * 0.5),
                value,
                theme::TEXT_SECONDARY,
            );
        }
        if let Some(hint) = click_hint {
            ui.add_space(theme::SPACE_XS);
            ui.label(
                text::body(12.0, BodyWeight::Regular)
                    .with_color(theme::TEXT_DIM)
                    .job(hint),
            );
        }
    });
}

/// Which of `count` samples spread across `plot` (see [`sample_fraction`]) is drawn nearest
/// `pointer_x`, measured against where each is drawn so the pick never disagrees with the line.
///
/// A pointer past either end takes the end sample rather than none: the plot is read by sweeping
/// along it, and a reading that blanked out at the edges would blank out exactly where the last
/// sample — the one a watcher checks most — is drawn.
fn nearest_sample(plot: Rect, pointer_x: f32, count: usize, last_step: f32) -> usize {
    let off = |index| (sample_x(plot, sample_fraction(index, count, last_step)) - pointer_x).abs();
    (0..count)
        .min_by(|&a, &b| off(a).total_cmp(&off(b)))
        .unwrap_or(0)
}

/// The legend's names, laid out, with the color and swatch of the line each names: a lead names
/// both its sides, the one above zero first. `None` for a plot with no lines.
fn legend_entries(ui: &Ui, series: &[Series<'_>]) -> Option<Vec<(Arc<Galley>, Color32, Swatch)>> {
    (!series.is_empty()).then(|| {
        legend_names(series)
            .into_iter()
            .map(|(label, color, swatch)| (text::column_label().galley(ui, label), color, swatch))
            .collect()
    })
}

/// Who the legend names, in order, each with its color and swatch.
fn legend_names<'a>(series: &'a [Series<'a>]) -> Vec<(&'a str, Color32, Swatch)> {
    series
        .iter()
        .flat_map(|line| match line.below {
            None => vec![line.owner(0.0)],
            Some((label, color)) => vec![line.owner(0.0), (label, color, Swatch::Down)],
        })
        .collect()
}

/// How wide the legend runs, from its first swatch to its last name.
fn legend_width(entries: &[(Arc<Galley>, Color32, Swatch)]) -> f32 {
    let names: f32 = entries
        .iter()
        .map(|(galley, _, _)| galley.size().x + LEGEND_SWATCH_WIDTH + theme::SPACE_XS)
        .sum();
    names + theme::SPACE_MD * entries.len().saturating_sub(1) as f32
}

/// Which of `ys` the pointer is nearest, or `None` when nothing is plotted there.
///
/// A tie goes to the first, which is the series the legend names first: two lines crossing under
/// the pointer are the one place the pick is arbitrary, and an arbitrary pick that at least never
/// changes is one the watcher can move away from.
fn nearest_series(ys: &[f32], pointer_y: f32) -> Option<usize> {
    ys.iter()
        .enumerate()
        .map(|(index, y)| (index, (y - pointer_y).abs()))
        .reduce(|best, candidate| match candidate.1 < best.1 {
            true => candidate,
            false => best,
        })
        .map(|(index, _)| index)
}

/// A bare line over its own baseline, for a value that only needs its shape read. Scaled to a round
/// number at or above the series' own peak.
pub fn sparkline(ui: &mut Ui, values: &[f32], size: Vec2, color: Color32) -> Response {
    let peak = nice_ceiling(values.iter().copied().fold(0.0f32, f32::max));
    sparkline_to(ui, values, peak, size, color)
}

/// The same line plotted against a `top` the caller decides.
///
/// A series whose own peak is not its scale needs this: a measurement with a floor under which
/// jitter must not be amplified to full height, or one the caller has already normalized and does
/// not want normalized again.
pub fn sparkline_to(ui: &mut Ui, values: &[f32], top: f32, size: Vec2, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let points = plot_points(rect, values, (0.0, top), 1.0);
    ui.painter().add(Shape::line_segment(
        [
            pos2(rect.left(), rect.bottom()),
            pos2(rect.right(), rect.bottom()),
        ],
        Stroke::new(theme::HAIRLINE, theme::TIER0_DIVIDER),
    ));
    if points.len() >= 2 {
        ui.painter().add(area_under(&points, rect.bottom(), color));
        ui.painter()
            .add(Shape::line(points, Stroke::new(LINE_WIDTH, color)));
    }
    response
}

/// How far along something is, from 0 to 1.
pub fn progress_bar(ui: &mut Ui, fraction: f32, color: Color32) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), PROGRESS_HEIGHT), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let corner_radius = theme::radius(theme::RADIUS_TIGHT);
    ui.painter()
        .rect_filled(rect, corner_radius, theme::alpha(GREY_BLUE40, 0.55));
    let mut filled = rect;
    filled.set_right(rect.left() + rect.width() * fraction.clamp(0.0, 1.0));
    if filled.width() > 0.0 {
        ui.painter().rect_filled(filled, corner_radius, color);
    }
    response
}

/// A bar split between two sides, each growing in from its own edge.
///
/// The two fractions are independent and need not add up to one: what is left over in the middle is
/// what neither side holds, which is exactly the reading a map-control bar wants.
pub fn share_bar(
    ui: &mut Ui,
    left_fraction: f32,
    right_fraction: f32,
    left_color: Color32,
    right_color: Color32,
) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), SHARE_HEIGHT), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let corner_radius = theme::radius(theme::RADIUS_TIGHT);
    ui.painter()
        .rect_filled(rect, corner_radius, theme::alpha(GREY_BLUE40, 0.45));

    let left_width = rect.width() * left_fraction.clamp(0.0, 1.0);
    let right_width = rect.width() * right_fraction.clamp(0.0, 1.0);
    // Neither side may cross the middle, so a stale pair of fractions cannot draw one side over the
    // other and make a losing player look like a winning one.
    let left_width = left_width.min(rect.width() - right_width);
    if left_width > 0.0 {
        ui.painter().rect_filled(
            Rect::from_min_size(rect.left_top(), vec2(left_width, rect.height())),
            corner_radius,
            left_color,
        );
    }
    if right_width > 0.0 {
        ui.painter().rect_filled(
            Rect::from_min_size(
                pos2(rect.right() - right_width, rect.top()),
                vec2(right_width, rect.height()),
            ),
            corner_radius,
            right_color,
        );
    }
    response
}

/// The stretches of `values` that have a value at every sample, each as the range of their indices.
fn valued_runs(values: &[f32]) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let mut start = None;
    for (index, value) in values.iter().enumerate() {
        match (value.is_finite(), start) {
            (true, None) => start = Some(index),
            (false, Some(from)) => {
                runs.push(from..index);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(from) = start {
        runs.push(from..values.len());
    }
    runs
}

/// The stretches of a plot's `count` samples that no series has a value for, each as the range of
/// their indices. A series shorter than the others holds at its last sample, as it is drawn.
fn blank_spans(series: &[Series<'_>], count: usize) -> Vec<Range<usize>> {
    let blank = |index: usize| {
        series.iter().all(|line| {
            line.values
                .get(index.min(line.values.len().saturating_sub(1)))
                .is_none_or(|value| !value.is_finite())
        })
    };
    let mut spans: Vec<Range<usize>> = Vec::new();
    for index in (0..count).filter(|&index| blank(index)) {
        match spans.last_mut() {
            Some(span) if span.end == index => span.end = index + 1,
            _ => spans.push(index..index + 1),
        }
    }
    spans
}

/// Maps samples onto a rect, oldest at the left edge and the last at the right (see
/// [`sample_fraction`]).
fn plot_points(rect: Rect, values: &[f32], scale: (f32, f32), last_step: f32) -> Vec<Pos2> {
    values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            pos2(
                sample_x(rect, sample_fraction(index, values.len(), last_step)),
                sample_y(rect, *value, scale),
            )
        })
        .collect()
}

/// How far across a plot the sample at `index` of `count` falls, from 0 at the first to 1 at the
/// last: a step apart, except that the last is `last_step` of a step past the one before it. A
/// single sample sits at the left edge.
fn sample_fraction(index: usize, count: usize, last_step: f32) -> f32 {
    let steps = match count {
        0 | 1 => 1.0,
        _ => (count - 2) as f32 + last_step.clamp(0.0, 1.0),
    }
    .max(f32::MIN_POSITIVE);
    (index as f32).min(steps) / steps
}

/// Where a sample `along` the plot (see [`sample_fraction`]) falls across `rect`.
fn sample_x(rect: Rect, along: f32) -> f32 {
    rect.left() + rect.width() * along
}

/// Where a value sits in a rect scaled from the first of `scale` at its bottom to the second at its
/// top, held to the rect.
fn sample_y(rect: Rect, value: f32, (bottom, top): (f32, f32)) -> f32 {
    value_y(rect, value.clamp(bottom, top), (bottom, top))
}

/// Where a value sits on the same scale, past the rect's edges for a value past its ends: a line
/// drawn through it leaves the rect there, cut by a painter clipped to it.
fn value_y(rect: Rect, value: f32, (bottom, top): (f32, f32)) -> f32 {
    let range = (top - bottom).max(f32::MIN_POSITIVE);
    rect.bottom() - rect.height() * (value - bottom) / range
}

/// Cuts a line of `points`, plotting `values`, where it crosses zero, which is drawn at `zero_y`:
/// each piece with whether it lies at or above zero. The crossing ends one piece and starts the
/// next, so the two meet.
fn split_at_zero(points: &[Pos2], values: &[f32], zero_y: f32) -> Vec<(Vec<Pos2>, bool)> {
    let mut pieces: Vec<(Vec<Pos2>, bool)> = Vec::new();
    for (index, (&point, &value)) in points.iter().zip(values).enumerate() {
        let above = value >= 0.0;
        match pieces.last_mut() {
            Some((piece, piece_above)) if *piece_above != above => {
                let before = values[index - 1];
                let along = before / (before - value);
                let from = points[index - 1];
                let crossing = pos2(from.x + (point.x - from.x) * along, zero_y);
                piece.push(crossing);
                pieces.push((vec![crossing, point], above));
            }
            Some((piece, _)) => piece.push(point),
            None => pieces.push((vec![point], above)),
        }
    }
    pieces
}

/// The washed area between a plotted line and `bottom`: its plot's bottom edge, or for a lead the
/// zero line.
fn area_under(points: &[egui::Pos2], bottom: f32, color: Color32) -> Shape {
    let mut mesh = Mesh::default();
    let fill = color.gamma_multiply(0.18);
    for point in points {
        mesh.colored_vertex(*point, fill);
        mesh.colored_vertex(pos2(point.x, bottom), fill);
    }
    for index in 0..points.len().saturating_sub(1) as u32 {
        let base = index * 2;
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 1, base + 3, base + 2);
    }
    Shape::mesh(mesh)
}

/// A round number at or above `value`, so an axis is labeled 600 rather than 587.
fn nice_ceiling(value: f32) -> f32 {
    if value <= 0.0 {
        return 1.0;
    }
    let magnitude = 10f32.powf(value.log10().floor());
    let steps = [1.0, 1.5, 2.0, 3.0, 5.0, 7.5, 10.0];
    for step in steps {
        let candidate = step * magnitude;
        if candidate >= value {
            return candidate;
        }
    }
    10.0 * magnitude
}

/// An axis label short enough to sit in the gutter: 1.2k rather than 1200.
fn short_number(value: f32) -> String {
    if value >= 10_000.0 {
        format!("{:.0}k", value / 1000.0)
    } else if value >= 1000.0 {
        format!("{:.1}k", value / 1000.0)
    } else {
        format!("{value:.0}")
    }
}

/// Seconds as the game clock shows them.
fn mmss(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_tops_are_round_numbers() {
        assert_eq!(nice_ceiling(587.0), 750.0);
        assert_eq!(nice_ceiling(1200.0), 1500.0);
        assert_eq!(nice_ceiling(0.0), 1.0);
    }

    #[test]
    fn a_percent_axis_runs_to_a_hundred_whatever_the_peak() {
        assert_eq!(ValueAxis::Percent.top(73.0), 100.0);
        assert_eq!(ValueAxis::Percent.top(0.0), 100.0);
        assert_eq!(ValueAxis::Counts.top(73.0), 75.0);
    }

    #[test]
    fn values_are_written_the_way_their_axis_counts_them() {
        assert_eq!(ValueAxis::Percent.label(50.0), "50%");
        assert_eq!(ValueAxis::Percent.label(63.6), "64%");
        assert_eq!(ValueAxis::Counts.label(1200.0), "1.2k");
    }

    #[test]
    fn a_chance_read_off_a_plot_is_never_written_as_certain() {
        assert_eq!(ValueAxis::Percent.reading(99.7), "99%");
        assert_eq!(ValueAxis::Percent.reading(0.2), "1%");
        assert_eq!(ValueAxis::Percent.reading(63.6), "64%");
        assert_eq!(ValueAxis::Percent.label(100.0), "100%");
        assert_eq!(ValueAxis::Percent.label(0.0), "0%");
        assert_eq!(ValueAxis::Counts.reading(1200.0), "1.2k");
    }

    #[test]
    fn a_line_breaks_where_it_has_no_value() {
        let values = [f32::NAN, f32::NAN, 1.0, 2.0, f32::NAN, 3.0, 4.0];
        assert_eq!(valued_runs(&values), vec![2..4, 5..7]);
        assert_eq!(valued_runs(&[1.0, 2.0]), vec![0..2]);
        assert!(valued_runs(&[f32::NAN]).is_empty());
    }

    #[test]
    fn a_stretch_is_blank_only_where_every_line_is() {
        let early = [f32::NAN, f32::NAN, f32::NAN, 60.0, 70.0];
        let late = [f32::NAN, 55.0, f32::NAN, 40.0, 30.0];
        fn series(values: &[f32]) -> Series<'_> {
            Series {
                label: "",
                color: Color32::WHITE,
                values,
                filled: false,
                below: None,
            }
        }
        assert_eq!(blank_spans(&[series(&early)], 5), vec![0..3]);
        assert_eq!(
            blank_spans(&[series(&early), series(&late)], 5),
            vec![0..1, 2..3]
        );
        assert!(blank_spans(&[series(&[1.0, 2.0])], 2).is_empty());
    }

    #[test]
    fn clock_labels_pad_seconds() {
        assert_eq!(mmss(0), "0:00");
        assert_eq!(mmss(65), "1:05");
        assert_eq!(mmss(1080), "18:00");
    }

    fn plot() -> Rect {
        Rect::from_min_size(pos2(100.0, 0.0), vec2(400.0, 150.0))
    }

    #[test]
    fn the_pointer_takes_the_sample_its_nearest_half_step_falls_on() {
        // Five samples over 400 points is one every hundred, so the step's own halves are where the
        // pick changes hands.
        assert_eq!(nearest_sample(plot(), 100.0, 5, 1.0), 0);
        assert_eq!(nearest_sample(plot(), 149.0, 5, 1.0), 0);
        assert_eq!(nearest_sample(plot(), 151.0, 5, 1.0), 1);
        assert_eq!(nearest_sample(plot(), 320.0, 5, 1.0), 2);
        assert_eq!(nearest_sample(plot(), 500.0, 5, 1.0), 4);
    }

    #[test]
    fn a_pointer_past_either_end_holds_at_the_end_sample() {
        assert_eq!(nearest_sample(plot(), -900.0, 5, 1.0), 0);
        assert_eq!(nearest_sample(plot(), 9000.0, 5, 1.0), 4);
    }

    #[test]
    fn a_plot_of_one_sample_or_none_has_only_the_first_to_pick() {
        assert_eq!(nearest_sample(plot(), 300.0, 1, 1.0), 0);
        assert_eq!(nearest_sample(plot(), 300.0, 0, 1.0), 0);
    }

    #[test]
    fn a_last_sample_short_of_a_step_is_drawn_where_it_was_taken() {
        // Five samples, the last half a step after the fourth: three and a half steps in all.
        assert_eq!(sample_fraction(0, 5, 0.5), 0.0);
        assert_eq!(sample_fraction(3, 5, 0.5), 3.0 / 3.5);
        assert_eq!(sample_fraction(4, 5, 0.5), 1.0);
        // Evenly spaced samples are a step apart all the way along.
        assert_eq!(sample_fraction(2, 5, 1.0), 0.5);
        assert_eq!(sample_fraction(4, 5, 1.0), 1.0);
    }

    #[test]
    fn the_pick_between_the_last_two_samples_changes_hands_halfway_across_their_gap() {
        // 400 points over three and a half steps put the fourth sample at about 443 and the last at
        // 500, so the pick between them changes hands at about 471.
        assert_eq!(nearest_sample(plot(), 465.0, 5, 0.5), 3);
        assert_eq!(nearest_sample(plot(), 478.0, 5, 0.5), 4);
        // Before the fourth sample, the pick changes hands at each whole step's half.
        assert_eq!(nearest_sample(plot(), 270.0, 5, 0.5), 1);
    }

    #[test]
    fn the_nearest_series_is_the_one_drawn_closest_above_or_below() {
        let ys = [40.0f32, 90.0, 120.0];
        assert_eq!(nearest_series(&ys, 0.0), Some(0));
        assert_eq!(nearest_series(&ys, 100.0), Some(1));
        assert_eq!(nearest_series(&ys, 119.0), Some(2));
        assert_eq!(nearest_series(&[], 50.0), None);
    }

    #[test]
    fn a_pointer_exactly_between_two_series_keeps_picking_the_first() {
        assert_eq!(nearest_series(&[40.0, 60.0], 50.0), Some(0));
        assert_eq!(nearest_series(&[60.0, 40.0], 50.0), Some(0));
    }

    #[test]
    fn a_lead_axis_runs_one_either_side_of_an_even_zero() {
        assert_eq!(ValueAxis::Lead.top(0.37), 1.0);
        assert_eq!(ValueAxis::Lead.bottom(0.37), -1.0);
        assert_eq!(ValueAxis::Lead.top(0.0), 1.0);
        assert_eq!(ValueAxis::Counts.bottom(73.0), 0.0);
        assert_eq!(ValueAxis::Percent.bottom(73.0), 0.0);
        assert_eq!(ValueAxis::Lead.label(2.0), "2");
        assert_eq!(ValueAxis::Lead.label(0.0), "0");
        assert_eq!(ValueAxis::Lead.label(-2.0), "-2");
        // Zero sits halfway up a plot that runs from -2 to 2.
        assert_eq!(sample_y(plot(), 0.0, (-2.0, 2.0)), 75.0);
        assert_eq!(sample_y(plot(), -2.0, (-2.0, 2.0)), 150.0);
        assert_eq!(sample_y(plot(), 50.0, (0.0, 100.0)), 75.0);
    }

    #[test]
    fn a_lead_read_off_a_plot_is_its_size_and_the_leaders_chance() {
        // Each unit is 1.5 times the leader's odds: a lead of 1 is 60%, of 2.34 is 72.1%, of 10 is
        // 98.3%. The chance is the leader's, whichever side leads, and no nearer certain than 99%.
        assert_eq!(ValueAxis::Lead.reading(1.0), "1.0 (60%)");
        assert_eq!(ValueAxis::Lead.reading(2.34), "2.3 (72%)");
        assert_eq!(ValueAxis::Lead.reading(-2.34), "2.3 (72%)");
        assert_eq!(ValueAxis::Lead.reading(10.0), "10.0 (98%)");
        assert_eq!(ValueAxis::Lead.reading(20.0), "20.0 (99%)");
        assert_eq!(ValueAxis::Lead.reading(-0.04), "0.0 (50%)");
        assert_eq!(ValueAxis::Lead.reading(0.0), "0.0 (50%)");
    }

    #[test]
    fn a_lead_axis_grows_by_whole_units_past_one_as_far_as_the_lead_goes() {
        assert_eq!(ValueAxis::Lead.top(1.0), 1.0);
        assert_eq!(ValueAxis::Lead.top(1.2), 2.0);
        assert_eq!(ValueAxis::Lead.bottom(1.2), -2.0);
        assert_eq!(ValueAxis::Lead.top(2.0), 2.0);
        assert_eq!(ValueAxis::Lead.top(2.3), 3.0);
        assert_eq!(ValueAxis::Lead.bottom(2.3), -3.0);
        assert_eq!(ValueAxis::Lead.top(3.9), 4.0);
        assert_eq!(ValueAxis::Lead.top(8.6), 9.0);
        assert_eq!(ValueAxis::Lead.bottom(23.2), -24.0);
        assert_eq!(ValueAxis::Lead.label(-24.0), "-24");
    }

    fn lead<'a>(values: &'a [f32]) -> Series<'a> {
        Series {
            label: "Rhynso",
            color: Color32::RED,
            values,
            filled: false,
            below: Some(("Sorrow", Color32::GREEN)),
        }
    }

    #[test]
    fn a_lead_belongs_to_the_side_it_favours_and_even_to_the_first() {
        let line = lead(&[]);
        assert_eq!(line.owner(12.0), ("Rhynso", Color32::RED, Swatch::Up));
        assert_eq!(line.owner(0.0), ("Rhynso", Color32::RED, Swatch::Up));
        assert_eq!(line.owner(-12.0), ("Sorrow", Color32::GREEN, Swatch::Down));
        let own = Series {
            below: None,
            ..lead(&[])
        };
        assert_eq!(own.owner(-12.0), ("Rhynso", Color32::RED, Swatch::Bar));
    }

    #[test]
    fn a_leads_legend_names_both_sides_the_one_above_zero_first() {
        let lines = [lead(&[])];
        assert_eq!(
            legend_names(&lines),
            vec![
                ("Rhynso", Color32::RED, Swatch::Up),
                ("Sorrow", Color32::GREEN, Swatch::Down),
            ]
        );
        let own = [Series {
            below: None,
            ..lead(&[])
        }];
        assert_eq!(
            legend_names(&own),
            vec![("Rhynso", Color32::RED, Swatch::Bar)]
        );
    }

    #[test]
    fn a_lead_line_is_cut_where_it_crosses_zero() {
        let values = [10.0, -10.0, -5.0, 15.0];
        let points: Vec<Pos2> = (0..4).map(|i| pos2(i as f32 * 100.0, -values[i])).collect();
        let pieces = split_at_zero(&points, &values, 0.0);
        assert_eq!(
            pieces,
            vec![
                (vec![points[0], pos2(50.0, 0.0)], true),
                (
                    vec![pos2(50.0, 0.0), points[1], points[2], pos2(225.0, 0.0)],
                    false
                ),
                (vec![pos2(225.0, 0.0), points[3]], true),
            ]
        );
    }

    #[test]
    fn a_lead_line_that_never_crosses_zero_is_one_piece() {
        let values = [0.0, 5.0, 0.0];
        let points: Vec<Pos2> = (0..3).map(|i| pos2(i as f32, -values[i])).collect();
        assert_eq!(
            split_at_zero(&points, &values, 0.0),
            vec![(points.clone(), true)]
        );
    }
}
