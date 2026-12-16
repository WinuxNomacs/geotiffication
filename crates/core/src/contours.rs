//! Lines of equal height.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::iter;
use std::ops::{ControlFlow, Range};
use std::path::{Path, PathBuf};

use crate::compute::check_rows;
use crate::convert::{ConvertOptions, Outlook, about_making};
use crate::error::{Error, Result};
use crate::job::OnProgress;
use crate::lines::{Draw, LineFile};
use crate::new_file::NewFile;
use crate::placed::Affine;
use crate::raster::Raster;
use crate::task::values_of;

/// More than this many are a mistake in the distance between them, or a surface with a value that should count as no data.
pub const MOST_LEVELS: usize = 10_000;

/// The points of lines that are not complete yet are held in memory, with 16 bytes each.
const MOST_HELD: usize = 64 * 1024 * 1024;

/// What a line costs besides its points, counted in points.
const LINE_COST: usize = 8;

/// How many rows, and how many points of lines, are worked on before it asks again whether to stop.
const ROWS_BETWEEN: usize = 64;
const POINTS_BETWEEN: usize = 100_000;

/// The heights that lines are drawn at.
#[derive(Debug, Clone, PartialEq)]
pub enum Levels {
    /// One every `interval`, so that one of them is `base`.
    Every {
        interval: f64,
        base: f64,
    },
    At(Vec<f64>),
}

/// What [`write_contours`] has written.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contours {
    pub lines: usize,
    pub lowest: f64,
    pub highest: f64,
    /// The file is a drawing without a coordinate system, so nothing in it says that its units are degrees.
    pub has_lost_degrees: bool,
}

/// What [`write_contours`] would draw its lines on. Reads none or few of the pixels.
pub fn preview_contours(source: &Raster, band: usize, options: &ConvertOptions) -> Result<Outlook> {
    let plan = values_of(source, band, options)?;
    let crs = options.crs.as_ref().or(source.info().crs.as_ref());
    Ok(plan.foretell(&[source], crs))
}

/// Writes the lines along which a band has the same value, with that value as their height: to GeoJSON, a Shapefile or DXF,
/// by the ending of the name. Heights are those at the middle of each pixel, and change evenly between them. Of the options,
/// those count that say where the pixels lie. Larger pixels give smoother lines.
pub fn write_contours(
    source: &Raster,
    band: usize,
    levels: &Levels,
    result: &Path,
    options: &ConvertOptions,
    on_progress: OnProgress,
) -> Result<Contours> {
    let write = || {
        let levels = Ladder::new(levels)?;
        let file = LineFile::named(result)?;
        let others = options.made_from.iter().map(PathBuf::as_path);
        let sources: Vec<&Path> = iter::once(source.info().path.as_path())
            .chain(others)
            .collect();
        let new = NewFile::create_with(result, file.others(), &sources, options.overwrite)?;
        let plan = values_of(source, band, options)?;
        if plan.window.width < 2 || plan.window.height < 2 {
            return Err(Error::new(format!(
                "lines lie between the middles of pixels, so it takes two rows and two columns or more: there are {} x {} pixels",
                plan.window.width, plan.window.height
            )));
        }
        check_rows(plan.window.width)?;
        let values = plan.computed.as_ref().expect("they are always computed");
        let crs = options.crs.as_ref().or(source.info().crs.as_ref());
        let transform = Affine(plan.transform.unwrap_or(Affine::UNPLACED.0));
        let mut reached = (f64::INFINITY, f64::NEG_INFINITY);
        let mut drawn = (f64::INFINITY, f64::NEG_INFINITY);
        // Many rows are read at once, and the lines in them can take minutes. So whether to stop is asked in between, too.
        let (on_progress, done) = (RefCell::new(on_progress), Cell::new(0.0));
        let look = || match (*on_progress.borrow_mut())(done.get()) {
            ControlFlow::Continue(()) => Ok(()),
            ControlFlow::Break(()) => Err(Error::cancelled()),
        };
        let lines = file.write(new.path(), crs, &look, |draw| {
            let mut points = Vec::new();
            let mut since = 0;
            let mut place = |height: f64, line: &[(f64, f64)]| {
                since += line.len() + LINE_COST;
                if since > POINTS_BETWEEN {
                    since = 0;
                    look()?;
                }
                drawn = (drawn.0.min(height), drawn.1.max(height));
                points.clear();
                points.extend(line.iter().map(|&point| transform.apply(point)));
                draw(height, &points)
            };
            let mut tracer = Tracer::new(&levels, plan.window.width, &mut place);
            let mut note = |part: f64| {
                done.set(part);
                (*on_progress.borrow_mut())(part)
            };
            values.rows(&mut note, &mut |rows, _| {
                for &value in rows.iter().filter(|value| value.is_finite()) {
                    reached = (reached.0.min(value), reached.1.max(value));
                }
                levels.check(reached)?;
                for (index, row) in rows.chunks_exact(plan.window.width).enumerate() {
                    if index % ROWS_BETWEEN == 0 {
                        look()?;
                    }
                    tracer.add(row)?;
                }
                Ok(())
            })?;
            tracer.finish()
        })?;
        if lines == 0 {
            return Err(Error::new(match reached.0 <= reached.1 {
                true => format!(
                    "no line has such a height: the values go from {} to {}",
                    reached.0, reached.1
                ),
                false => "it holds no data there".to_owned(),
            }));
        }
        new.finish()?;
        Ok(Contours {
            lines,
            lowest: drawn.0,
            highest: drawn.1,
            has_lost_degrees: file == LineFile::Dxf
                && crs.is_some_and(|crs| crs.reference().is_ok_and(|crs| crs.is_geographic())),
        })
    };
    write().map_err(|error| {
        let doing = format_args!("cannot draw contours in {}", result.display());
        about_making(error, doing)
    })
}

/// Levels that have been checked. They are counted, and the number of one says how high it is.
struct Ladder(Levels);

impl Ladder {
    fn new(levels: &Levels) -> Result<Self> {
        let wrong = |message: &str| Err(Error::new(message));
        match levels {
            Levels::Every { interval, base } => {
                if !(interval.is_finite() && *interval > 0.0) {
                    return wrong("the distance between two lines must be more than 0");
                }
                if !base.is_finite() {
                    return wrong("the height to count from must be a number");
                }
                Ok(Ladder(levels.clone()))
            }
            Levels::At(heights) => {
                if heights.is_empty() {
                    return wrong("it takes at least one height");
                }
                if heights.len() > MOST_LEVELS {
                    return Err(Error::new(format!(
                        "it takes at most {MOST_LEVELS} heights"
                    )));
                }
                if !heights.iter().all(|height| height.is_finite()) {
                    return wrong("a height must be a number");
                }
                let mut heights = heights.clone();
                heights.sort_by(f64::total_cmp);
                heights.dedup();
                Ok(Ladder(Levels::At(heights)))
            }
        }
    }

    /// Fails when values that go from the first to the second one take too many lines.
    fn check(&self, (low, high): (f64, f64)) -> Result<()> {
        let Levels::Every { interval, base } = &self.0 else {
            return Ok(());
        };
        let count = (high - low) / interval;
        let farthest = (low - base).abs().max((high - base).abs()) / interval;
        // Beyond the second limit, two levels after each other can be the same number.
        if low < high && !(count <= MOST_LEVELS as f64 && farthest < 1e15) {
            return Err(Error::new(format!(
                "a line every {interval} would give more than {MOST_LEVELS} heights, since the values go from {low} to {high}"
            )));
        }
        Ok(())
    }

    fn height(&self, number: i64) -> f64 {
        match &self.0 {
            Levels::Every { interval, base } => base + number as f64 * interval,
            Levels::At(heights) => heights[number as usize],
        }
    }

    /// Those above the first value, up to the second one.
    fn between(&self, low: f64, high: f64) -> Range<i64> {
        match &self.0 {
            Levels::Every { interval, base } => {
                // Dividing rounds, and the same line must be found from both sides, so the height itself decides.
                let mut first = ((low - base) / interval).floor() as i64;
                while self.height(first) <= low {
                    first += 1;
                }
                let mut end = first;
                let likely = ((high - base) / interval).floor() as i64;
                if likely > first {
                    end = likely;
                }
                while end > first && self.height(end - 1) > high {
                    end -= 1;
                }
                while self.height(end) <= high {
                    end += 1;
                }
                first..end
            }
            Levels::At(heights) => {
                let first = heights.partition_point(|&height| height <= low);
                let count = heights[first..].partition_point(|&height| height <= high);
                first as i64..(first + count) as i64
            }
        }
    }
}

/// No line crosses there, or it has gone on already.
const NONE: u32 = u32::MAX;

/// Where the lines cross the sides between neighbours: for each side the first level and the place of its first line, with
/// one line for each level.
#[derive(Default)]
struct Crossings {
    sides: Vec<(i64, usize)>,
    lines: Vec<u32>,
}

impl Crossings {
    fn clear(&mut self) {
        self.sides.clear();
        self.lines.clear();
    }

    /// Adds a side that no line has reached yet.
    fn add(&mut self, levels: Range<i64>) {
        self.sides.push((levels.start, self.lines.len()));
        let count = (levels.end - levels.start).max(0) as usize;
        self.lines.resize(self.lines.len() + count, NONE);
    }

    /// The place of a level on a side.
    fn place(&self, side: usize, level: i64) -> Option<usize> {
        let &(first, start) = self.sides.get(side)?;
        let end = (self.sides.get(side + 1)).map_or(self.lines.len(), |&(_, start)| start);
        let place = start + usize::try_from(level - first).ok()?;
        (place < end).then_some(place)
    }
}

/// Where an end of a line waits for more: one of the four lists of crossings, and the place in it.
#[derive(Clone, Copy, PartialEq)]
struct Waiting {
    list: usize,
    place: usize,
}

/// A line that can still grow. Higher ground always lies on the same side of it, so the end of one only ever meets the start
/// of another.
#[derive(Default)]
struct Line {
    level: i64,
    points: VecDeque<(f64, f64)>,
    start: Option<Waiting>,
    end: Option<Waiting>,
}

/// Follows the lines from one row of pixels to the next. Between two rows, each square with a pixel at every corner is
/// crossed by them from side to side ("marching squares").
struct Tracer<'a> {
    levels: &'a Ladder,
    above: Vec<f64>,
    row: usize,
    /// On the sides between the pixels of the row above and of this one, then on the left and the right side of a square.
    /// The two of each pair change places.
    crossings: [Crossings; 4],
    top: usize,
    left: usize,
    lines: Vec<Line>,
    free: Vec<u32>,
    held: usize,
    draw: Draw<'a>,
    drawn: Vec<(f64, f64)>,
}

/// A side of a square: where its line waits, if one is there, and the point where the level lies on it.
#[derive(Clone, Copy)]
struct Side {
    waiting: Option<Waiting>,
    point: (f64, f64),
}

impl<'a> Tracer<'a> {
    fn new(levels: &'a Ladder, width: usize, draw: Draw<'a>) -> Self {
        Tracer {
            levels,
            above: vec![f64::NAN; width],
            row: 0,
            crossings: Default::default(),
            top: 0,
            left: 2,
            lines: Vec::new(),
            free: Vec::new(),
            held: 0,
            draw,
            drawn: Vec::new(),
        }
    }

    /// Takes the next row. A pixel without data is not a number.
    fn add(&mut self, row: &[f64]) -> Result<()> {
        let bottom = 1 - self.top;
        self.crossings[bottom].clear();
        self.crossings[self.left].clear();
        for column in 0..row.len().saturating_sub(1) {
            let corners = [
                self.above[column],
                self.above[column + 1],
                row[column + 1],
                row[column],
            ];
            let right = 5 - self.left;
            self.crossings[right].clear();
            let low = corners.iter().copied().fold(f64::INFINITY, f64::min);
            let high = corners.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            // An infinite height has no place between others.
            let is_whole = corners.iter().all(|corner| corner.is_finite());
            let levels = match is_whole && low < high {
                true => self.levels.between(low, high),
                false => 0..0,
            };
            if levels.is_empty() {
                self.crossings[bottom].add(0..0);
            } else {
                let on = |one: f64, other: f64| self.levels.between(one.min(other), one.max(other));
                self.crossings[bottom].add(on(corners[3], corners[2]));
                self.crossings[right].add(on(corners[1], corners[2]));
                for level in levels {
                    self.cross(column, &corners, level)?;
                }
            }
            self.give_up(self.left)?;
            self.left = right;
        }
        self.give_up(self.left)?;
        self.give_up(self.top)?;
        self.top = bottom;
        self.above.copy_from_slice(row);
        self.row += 1;
        Ok(())
    }

    /// Draws what is left.
    fn finish(mut self) -> Result<()> {
        self.give_up(self.top)
    }

    /// Leads a level through the square whose left side is at this column. Its corners go clockwise from the top left.
    fn cross(&mut self, column: usize, corners: &[f64; 4], level: i64) -> Result<()> {
        let height = self.levels.height(level);
        let is_high = corners.map(|corner| corner >= height);
        // Clockwise from the top. Where the ground falls below the level, a line begins, and where it rises, one ends.
        let falls = [0, 1, 2, 3].map(|side| is_high[side] && !is_high[(side + 1) % 4]);
        let rises = [0, 1, 2, 3].map(|side| !is_high[side] && is_high[(side + 1) % 4]);
        let is_saddle = falls.iter().filter(|&&falls| falls).count() == 2;
        // The middle of a saddle says whether its two high corners are joined, or its two low ones.
        let goes_on = !is_saddle || corners.iter().sum::<f64>() / 4.0 >= height;
        for from in (0..4).filter(|&side| falls[side]) {
            let steps = if goes_on { [1, 2, 3] } else { [3, 2, 1] };
            let to = steps.map(|step| (from + step) % 4);
            let to = to.into_iter().find(|&side| rises[side]);
            let to = to.expect("what falls below a level on the way round rises above it again");
            let side = |side| self.side(side, column, corners, level, height);
            let (from, to) = (side(from), side(to));
            self.join(level, from, to)?;
        }
        Ok(())
    }

    fn side(
        &self,
        side: usize,
        column: usize,
        corners: &[f64; 4],
        level: i64,
        height: f64,
    ) -> Side {
        let (list, place) = match side {
            0 => (self.top, column),
            1 => (5 - self.left, 0),
            2 => (1 - self.top, column),
            _ => (self.left, 0),
        };
        // Always from the left or from the top, so that both squares at a side find the same point.
        let (from, to) = [(0, 1), (1, 2), (3, 2), (0, 3)][side];
        let part = (height - corners[from]) / (corners[to] - corners[from]);
        let (x, y) = (column as f64 + 0.5, self.row as f64 - 0.5);
        let place = self.crossings[list].place(place, level);
        Side {
            waiting: place.map(|place| Waiting { list, place }),
            point: match side {
                0 => (x + part, y),
                1 => (x + 1.0, y + part),
                2 => (x + part, y + 1.0),
                _ => (x, y + part),
            },
        }
    }

    /// Takes the line that waits at a side, if one does.
    fn take(&mut self, side: Side) -> Option<usize> {
        let Waiting { list, place } = side.waiting?;
        let line = std::mem::replace(&mut self.crossings[list].lines[place], NONE);
        (line != NONE).then_some(line as usize)
    }

    /// Has the line wait at a side that it has just reached.
    fn wait(&mut self, line: usize, side: Side) -> Option<Waiting> {
        // On the sides at the top and on the left nothing follows.
        let waiting = (side.waiting).filter(|it| it.list != self.top && it.list != self.left)?;
        self.crossings[waiting.list].lines[waiting.place] = line as u32;
        Some(waiting)
    }

    /// Draws a line from one side of a square to another.
    fn join(&mut self, level: i64, from: Side, to: Side) -> Result<()> {
        match (self.take(from), self.take(to)) {
            (None, None) => {
                let line = match self.free.pop() {
                    Some(line) => line as usize,
                    None => {
                        self.lines.push(Line::default());
                        self.lines.len() - 1
                    }
                };
                let (start, end) = (self.wait(line, from), self.wait(line, to));
                let new = &mut self.lines[line];
                new.level = level;
                new.points.extend([from.point, to.point]);
                (new.start, new.end) = (start, end);
                self.hold(2 + LINE_COST)?;
                self.draw_complete(line)
            }
            (Some(line), None) => {
                self.lines[line].points.push_back(to.point);
                self.lines[line].end = self.wait(line, to);
                self.hold(1)?;
                self.draw_complete(line)
            }
            (None, Some(line)) => {
                self.lines[line].points.push_front(from.point);
                self.lines[line].start = self.wait(line, from);
                self.hold(1)?;
                self.draw_complete(line)
            }
            (Some(one), Some(other)) if one == other => {
                let line = &mut self.lines[one];
                let first = line.points[0];
                line.points.push_back(first);
                (line.start, line.end) = (None, None);
                self.hold(1)?;
                self.draw_complete(one)
            }
            (Some(before), Some(after)) => {
                // The shorter one moves to the longer one.
                let is_longer = self.lines[before].points.len() >= self.lines[after].points.len();
                let (kept, moved) = if is_longer {
                    (before, after)
                } else {
                    (after, before)
                };
                let mut gone = std::mem::take(&mut self.lines[moved]);
                let line = &mut self.lines[kept];
                let waiting = if is_longer {
                    line.points.append(&mut gone.points);
                    line.end = gone.end;
                    gone.end
                } else {
                    for point in gone.points.into_iter().rev() {
                        line.points.push_front(point);
                    }
                    line.start = gone.start;
                    gone.start
                };
                if let Some(Waiting { list, place }) = waiting {
                    self.crossings[list].lines[place] = kept as u32;
                }
                self.free.push(moved as u32);
                self.held -= LINE_COST;
                self.draw_complete(kept)
            }
        }
    }

    fn hold(&mut self, points: usize) -> Result<()> {
        self.held += points;
        match self.held > MOST_HELD {
            true => Err(Error::new(
                "the lines take too much memory: choose a larger distance between them, or larger pixels",
            )),
            false => Ok(()),
        }
    }

    /// The lines that still wait in a list will not go on.
    fn give_up(&mut self, list: usize) -> Result<()> {
        for place in 0..self.crossings[list].lines.len() {
            let line = std::mem::replace(&mut self.crossings[list].lines[place], NONE);
            if line == NONE {
                continue;
            }
            let here = Some(Waiting { list, place });
            let waiting = &mut self.lines[line as usize];
            if waiting.start == here {
                waiting.start = None;
            }
            if waiting.end == here {
                waiting.end = None;
            }
            self.draw_complete(line as usize)?;
        }
        Ok(())
    }

    /// Draws a line when neither of its ends waits for more.
    fn draw_complete(&mut self, line: usize) -> Result<()> {
        let complete = &mut self.lines[line];
        if complete.start.is_some() || complete.end.is_some() {
            return Ok(());
        }
        self.held -= complete.points.len() + LINE_COST;
        self.drawn.clear();
        self.drawn.extend(complete.points.drain(..));
        // One long line must not keep its memory for all short ones after it.
        complete.points.shrink_to(64);
        // Where a height is exactly that of a pixel, several points lie on it.
        self.drawn.dedup();
        let height = self.levels.height(complete.level);
        self.free.push(line as u32);
        let is_ring = self.drawn.first() == self.drawn.last();
        // Around a single pixel with that height there is nothing to see.
        match self.drawn.len() >= if is_ring { 4 } else { 2 } {
            true => (self.draw)(height, &self.drawn),
            false => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is held is counted, and the count is the only limit.
    #[test]
    fn drawn_lines_give_their_memory_back() {
        let ladder = Ladder::new(&Levels::At(vec![20.0, 50.5, 80.0])).unwrap();
        let mut count = 0;
        let mut draw = |_: f64, _: &[(f64, f64)]| {
            count += 1;
            Ok(())
        };
        let mut tracer = Tracer::new(&ladder, 50, &mut draw);
        for row in 0..50 {
            let heights: Vec<f64> = (0..50)
                .map(|column| f64::from((row * 50 + column) * 7919 % 101))
                .collect();
            tracer.add(&heights).unwrap();
            assert!(tracer.held > 0 || row == 0);
        }
        tracer.give_up(tracer.top).unwrap();
        assert_eq!(tracer.held, 0);
        assert_eq!(tracer.free.len(), tracer.lines.len());
        tracer.hold(MOST_HELD).unwrap();
        let error = tracer.hold(1).unwrap_err().to_string();
        assert!(error.contains("too much memory"), "{error}");
        assert!(count > 100);
    }
}
