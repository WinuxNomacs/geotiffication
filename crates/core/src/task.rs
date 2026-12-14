//! Computing a new file with one band from the values of others.

use std::path::Path;

use crate::compute::{Computed, Marking, Work, WorkRule};
use crate::convert::{
    ConvertOptions, Outlook, Plan, Resampling, about_making, check_can_be_computed,
    check_is_one_image, check_pixel_size, check_storing, kept, moved, store_again, write_new,
};
use crate::crs::Conversion;

use crate::error::{Error, Result};
use crate::formula::{Formula, Named};
use crate::job::OnProgress;
use crate::numbers::Numbers;
use crate::patches::Patches;
use crate::placed::Affine;
use crate::raster::{BandInfo, Raster, check_block_size};
use crate::reclassify::Reclassification;
use crate::sheets::{Grid, Joining, Sheet, arrange};

/// What to compute.
#[derive(Debug, Clone, PartialEq)]
pub enum Task {
    /// Over any number of files.
    Calculate(Formula),
    /// New values for a band of one file, counted from 1.
    Reclassify {
        band: usize,
        table: Reclassification,
    },
    /// Small patches in a band of one file take the value around them.
    RemovePatches { band: usize, patches: Patches },
}

impl Task {
    fn name(&self) -> &'static str {
        match self {
            Task::Calculate(_) => "calculate",
            Task::Reclassify { .. } => "reclassify",
            Task::RemovePatches { .. } => "remove small patches into",
        }
    }
}

/// What [`compute`] would make. Reads none or few of the pixels.
pub fn preview_computed(task: &Task, files: &[Named], options: &ConvertOptions) -> Result<Outlook> {
    let plan = planned(task, files, options)?;
    let used = plan.sources();
    let first = used[0].info().crs.as_ref();
    Ok(plan.foretell(&used, options.crs.as_ref().or(first)))
}

/// Writes a new file with one band, and checks it before it takes its name. Values are those that the bands stand for, with
/// their scale and offset. Where several files are used, it lies where all have data, in the coordinate system of the first
/// one, with the pixels of the one with the finest ones, unless the options say otherwise.
pub fn compute(
    task: &Task,
    files: &[Named],
    result: &Path,
    options: &ConvertOptions,
    on_progress: OnProgress,
) -> Result<()> {
    let sources: Vec<&Path> = (files.iter())
        .map(|file| file.raster.info().path.as_path())
        .collect();
    write_new(&sources, result, options.overwrite, |new| {
        let plan = planned(task, files, options)?;
        plan.check_room(new, options.compression)?;
        let Task::RemovePatches { patches, .. } = task else {
            return plan.write(new, options, on_progress);
        };
        let path = plan.write_aside(new, &mut |done| on_progress(done * 0.3))?;
        patches.remove(&path, &mut |done| on_progress(0.3 + done * 0.4))?;
        let pixels = Raster::open(&path)?;
        let rest = &mut |done| on_progress(0.7 + done * 0.3);
        store_again(&pixels, new, options, true, rest)
    })
    .map_err(|error| {
        let doing = format_args!("cannot {} {}", task.name(), result.display());
        about_making(error, doing)
    })
}

fn planned<'a>(task: &Task, files: &[Named<'a>], options: &ConvertOptions) -> Result<Plan<'a>> {
    if options.fill_gaps.is_some() {
        return Err(Error::new("gaps are filled in a step of its own"));
    }
    if !options.bands.is_empty() {
        return Err(Error::new("the result has only one band"));
    }
    let only = || match files {
        [file] => Ok(file.raster),
        _ => Err(Error::new("it takes one file")),
    };
    match task {
        Task::Calculate(formula) => {
            let program = formula.bind(files)?;
            let inputs: Vec<Input> = (program.inputs.iter())
                .map(|&(file, band)| Input {
                    source: files[file].raster,
                    band,
                })
                .collect();
            let numbers = match program.is_truth() {
                true => Numbers::UInt8,
                false => match inputs.iter().any(|input| has_many_digits(input.about())) {
                    true => Numbers::Float64,
                    false => Numbers::Float32,
                },
            };
            let working = Working {
                numbers,
                has_classes: program.is_truth(),
                can_make_gaps: program.can_make_gaps(),
                rule: WorkRule::Formula(program),
            };
            working.plan(&inputs, options)
        }
        Task::Reclassify { band, table } => {
            let source = only()?;
            let about = source.number_band(*band)?;
            let is_plain = about.conversion == (1.0, 0.0);
            let old = Numbers::named(&about.data_type).filter(|_| is_plain);
            let working = Working {
                numbers: table.numbers(old),
                has_classes: table.gives_classes(),
                can_make_gaps: table.can_make_gaps(),
                rule: WorkRule::Table(table.lookup(old == Some(Numbers::Float32))),
            };
            let input = Input {
                source,
                band: *band,
            };
            working.plan(&[input], options)
        }
        Task::RemovePatches { band, patches } => {
            let source = only()?;
            source.number_band(*band)?;
            patches.check()?;
            let options = ConvertOptions {
                bands: vec![*band],
                ..options.clone()
            };
            let plan = Plan::of(&[source], None, &options, false)?;
            let numbers = plan.computed.as_ref().map(|computed| computed.numbers);
            if !numbers.is_some_and(Numbers::is_whole) {
                return Err(Error::new(
                    "only whole numbers form patches: choose such a kind of number for the result, or reclassify the file first",
                ));
            }
            Ok(plan)
        }
    }
}

/// Whether 32 bits are too few for the fractions that come of its values.
fn has_many_digits(band: &BandInfo) -> bool {
    ["UInt32", "Int32", "UInt64", "Int64", "Float64"].contains(&band.data_type.as_str())
}

/// A band, counted from 1.
#[derive(Clone, Copy)]
struct Input<'a> {
    source: &'a Raster,
    band: usize,
}

impl<'a> Input<'a> {
    fn about(&self) -> &'a BandInfo {
        &self.source.info().bands[self.band - 1]
    }

    /// Whether it is the band that hides pixels of the others.
    fn is_hiding(&self) -> bool {
        self.source.hiding_band() == Some(self.band)
    }
}

struct Working {
    rule: WorkRule,
    /// What the result has unless another kind is asked for.
    numbers: Numbers,
    /// Whether the result has values between which lies no meaning.
    has_classes: bool,
    /// Whether a pixel can end up without data that had some.
    can_make_gaps: bool,
}

impl Working {
    fn plan<'a>(self, inputs: &[Input<'a>], options: &ConvertOptions) -> Result<Plan<'a>> {
        let sheets = sheets(inputs);
        let mut sources: Vec<&Raster> = Vec::new();
        for sheet in &sheets {
            if !sources
                .iter()
                .any(|known| std::ptr::eq(*known, sheet.source))
            {
                sources.push(sheet.source);
            }
        }
        for source in &sources {
            let mut bands = source.info().bands.iter();
            (check_is_one_image(source))
                .and_then(|()| bands.try_for_each(|band| check_block_size(band.block_size)))
                .and_then(|()| check_can_be_computed(source))
                .map_err(|error| match sources.len() {
                    1 => error,
                    _ => error.context(source.info().path.display()),
                })?;
        }
        check_pixel_size(options.pixel_size)?;
        let numbers = options.numbers.unwrap_or(self.numbers);
        check_storing(options, Some(numbers), 1, false)?;

        let first = sources[0];
        let Common {
            sheets,
            grid,
            resampling,
        } = common_grid(sheets, &sources, options)?;
        let mut places = vec![grid.whole(); inputs.len()];
        for sheet in &sheets {
            for &slot in &sheet.slots {
                places[slot] = sheet.place;
            }
        }
        let reach = match &self.rule {
            WorkRule::Formula(program) => program.reach(&places),
            WorkRule::Table(_) => Some(places[0]),
        };
        let reach = reach.ok_or_else(|| {
            Error::new("no pixel can have a value: the files do not overlap where the formula needs them all")
        })?;
        let crs = options.crs.as_ref().or(first.info().crs.as_ref());
        let (window, fill) = kept(options.cut.as_ref(), grid, crs)?;
        let window = (window.overlap(reach))
            .ok_or_else(|| Error::new("the area to keep lies outside the files"))?;

        let inputs_have_gaps = sheets.iter().any(|sheet| {
            sheet.opacity.is_some()
                || sheet.source.info().has_mask
                || sheet.warped.is_some()
                || sheet.has_fractions()
                || sheet.bands().any(|band| band.nodata.is_some())
                || window.overlap(sheet.place) != Some(window)
        });
        let marking = if !numbers.is_whole() {
            Marking::Nodata(f64::NAN)
        } else if inputs_have_gaps || fill.is_some() || self.can_make_gaps {
            // No value is safe to stand for no data, since any can be a result.
            Marking::Mask
        } else {
            Marking::None
        };
        let is_placed = first.transform().is_some();
        let transform = is_placed.then(|| moved(grid.transform, window));
        let crs = match crs {
            Some(crs) => Some(crs.reference()?),
            None => None,
        };
        Ok(Plan {
            source: first,
            picked: vec![1],
            window,
            transform,
            pixel_bytes: numbers.bytes(),
            resampling,
            has_classes: self.has_classes,
            computed: Some(Computed {
                bands: (inputs.iter().map(|input| (input.source, input.band))).collect(),
                names: Vec::new(),
                crs,
                transform,
                grid: grid.size,
                window,
                picked: vec![1],
                colours: (1..=inputs.len()).collect(),
                opacity: None,
                gaps: None,
                work: Some(Work {
                    rule: self.rule,
                    conversions: (inputs.iter().map(|input| input.about().conversion)).collect(),
                }),
                fill,
                numbers,
                fit: options.fit,
                marking,
                sheets,
            }),
        })
    }
}

/// One for the bands of each file. A band that hides the pixels of the others does not hide its own.
fn sheets<'a>(inputs: &[Input<'a>]) -> Vec<Sheet<'a>> {
    let mut sheets: Vec<Sheet> = Vec::new();
    for (slot, input) in inputs.iter().enumerate() {
        let opacity = input.source.hiding_band().filter(|_| !input.is_hiding());
        let known = (sheets.iter_mut())
            .find(|sheet| std::ptr::eq(sheet.source, input.source) && sheet.opacity == opacity);
        match known {
            Some(sheet) => {
                sheet.colours.push(input.band);
                sheet.slots.push(slot);
            }
            None => sheets.push(Sheet::new(
                input.source,
                vec![input.band],
                vec![slot],
                opacity,
            )),
        }
    }
    sheets
}

/// The files on one grid.
struct Common<'a> {
    sheets: Vec<Sheet<'a>>,
    grid: Grid,
    resampling: Option<Resampling>,
}

fn common_grid<'a>(
    mut sheets: Vec<Sheet<'a>>,
    sources: &[&Raster],
    options: &ConvertOptions,
) -> Result<Common<'a>> {
    let first = sources[0].info();
    let own = Grid {
        transform: sources[0].transform().unwrap_or(Affine::UNPLACED.0),
        size: (first.width, first.height),
    };
    if options.crs.is_some() {
        if first.crs.is_none() {
            return Err(Error::new(
                "the file has no coordinate system, so it cannot be converted to another",
            ));
        }
        if sources[0].transform().is_none() {
            return Err(Error::new(
                "the file does not say where it lies, so it cannot be converted to another coordinate system",
            ));
        }
    }
    let crs = options.crs.as_ref().or(first.crs.as_ref());
    // Most files: their pixels lie on each other already, also where their sides do not point north.
    let mut is_same = options.pixel_size.is_none();
    for source in sources {
        let info = source.info();
        is_same &= source.transform() == sources[0].transform()
            && (info.width, info.height) == own.size
            && match (&info.crs, crs) {
                (Some(own), Some(wanted)) => Conversion::between(own, wanted)?.is_none(),
                (own, wanted) => own.is_none() && wanted.is_none(),
            };
    }
    if is_same {
        return Ok(Common {
            sheets,
            grid: own,
            resampling: None,
        });
    }
    for sheet in &mut sheets {
        sheet.has_classes =
            sheet.bands().any(|band| band.palette.is_some()) || sheet.source.seems_classified();
    }
    let (grid, resampling) = arrange(
        &mut sheets,
        Some(Joining::AsBands),
        crs,
        options.pixel_size,
        options.resampling,
    )?;
    Ok(Common {
        sheets,
        grid,
        resampling,
    })
}
