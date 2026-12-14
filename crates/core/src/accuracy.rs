use std::ffi::{CStr, CString, c_char, c_double, c_int};
use std::fmt;
use std::marker::{PhantomData, PhantomPinned};
use std::ptr::{self, NonNull};

use crate::crs::{Conversion, Crs, convert_points};
use crate::engine;
use crate::error::{Error, Result, printable};

/// How well a place keeps its position when it is converted to another coordinate system. Those with the same datum differ
/// only by a formula, others by measurements.
#[derive(Debug, Clone, PartialEq)]
pub struct Accuracy {
    /// About how far off it can be, as the makers of the method say. 0 when the conversion is exact, and `None` when nobody
    /// says, such as when no method is known and both datums are taken to be the same.
    pub metres: Option<f64>,
    /// A correction grid that would make it more than twice as accurate, but is not part of this program. For NAD83 in the
    /// USA and around it there is always one that only halves 4 m, which is not worth a word.
    pub missing: Option<MissingGrid>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MissingGrid {
    /// The name of its file.
    pub name: String,
    /// How many other grids it takes that are not here either.
    pub others: usize,
    /// How far off a place could be with it.
    pub metres: f64,
}

impl Accuracy {
    pub fn is_exact(&self) -> bool {
        self.metres == Some(0.0)
    }
}

/// One or two sentences.
impl fmt::Display for Accuracy {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.metres {
            Some(0.0) => f.write_str("Converting the coordinates is exact.")?,
            Some(metres) => write!(f, "Places can be off by about {metres} m.")?,
            None => {
                f.write_str("It is not known how far off places can be: it may be 100 m or more.")?
            }
        }
        if let Some(grid) = &self.missing {
            let MissingGrid { name, metres, .. } = grid;
            let others = match grid.others {
                0 => String::new(),
                1 => " and another one".into(),
                count => format!(" and {count} others"),
            };
            write!(
                f,
                " With the correction grid {name}{others}, which this program does not have, it would be about {metres} m."
            )?;
        }
        Ok(())
    }
}

/// How accurate a conversion from one coordinate system to another is at `place`, an easting and northing, or longitude and
/// latitude, in the first one. It can differ between countries.
pub fn accuracy(from: &Crs, to: &Crs, place: (f64, f64)) -> Result<Accuracy> {
    engine::start();
    let exact = Accuracy {
        metres: Some(0.0),
        missing: None,
    };
    let Some(conversion) = Conversion::between(from, to)? else {
        return Ok(exact);
    };
    let context = Context::new()?;
    let (source, target) = (context.crs(from)?, context.crs(to)?);
    if context.have_same_datum(&source, &target) {
        return Ok(exact);
    }

    // PROJ's own choice between the methods it knows. That of GDAL, which does the work, follows the same rules.
    let mut converted = [place];
    conversion.convert(&mut converted);
    let metres = context
        .method_at(&source, &target, place)
        .filter(|(_, result)| is_same_place(*result, converted[0]))
        .and_then(|(method, _)| context.stated_accuracy(&method));

    let wgs84 = Crs::from_epsg(4326)?;
    let missing = match convert_points(from, &wgs84, &[place])?[0] {
        Some(place) => context.missing_grid(&source, &target, place, metres),
        None => None,
    };
    Ok(Accuracy { metres, missing })
}

/// Whether two results of the same method are equal but for rounding, in degrees or in metres.
fn is_same_place(one: (f64, f64), other: (f64, f64)) -> bool {
    let size = other.0.abs().max(other.1.abs()).max(1.0);
    (one.0 - other.0).hypot(one.1 - other.1) <= size * 1e-9
}

/// PROJ's memory for what it finds and its last error.
struct Context(NonNull<PJ_CONTEXT>);

impl Context {
    fn new() -> Result<Self> {
        // SAFETY: takes no arguments, and the result is freed once, by `drop`.
        let context = NonNull::new(unsafe { proj_context_create() })
            .map(Context)
            .ok_or_else(|| Error::new("PROJ does not start"))?;
        // SAFETY: the context is valid. Its errors would go to the console.
        unsafe { proj_log_level(context.0.as_ptr(), NO_MESSAGES) };
        Ok(context)
    }

    fn crs(&self, crs: &Crs) -> Result<Object<'_>> {
        let definition = CString::new(crs.definition()?)
            .map_err(|_| Error::new("the coordinate system holds a zero"))?;
        // SAFETY: both are valid during the call.
        self.object(unsafe { proj_create(self.0.as_ptr(), definition.as_ptr()) })
            .ok_or_else(|| Error::new(format!("PROJ does not know {}", crs.name)))
    }

    /// Takes over an object that PROJ has just made.
    fn object(&self, object: *mut PJ) -> Option<Object<'_>> {
        NonNull::new(object).map(|object| Object(object, PhantomData))
    }

    fn have_same_datum(&self, one: &Object, other: &Object) -> bool {
        let datum = |crs: &Object| {
            // SAFETY: the context and the objects are valid, and both results are new ones.
            unsafe {
                let geodetic =
                    self.object(proj_crs_get_geodetic_crs(self.0.as_ptr(), crs.pointer()))?;
                self.object(proj_crs_get_datum_forced(
                    self.0.as_ptr(),
                    geodetic.pointer(),
                ))
            }
        };
        match (datum(one), datum(other)) {
            // SAFETY: all three are valid.
            (Some(one), Some(other)) => unsafe {
                proj_is_equivalent_to_with_ctx(
                    self.0.as_ptr(),
                    one.pointer(),
                    other.pointer(),
                    EQUIVALENT,
                ) != 0
            },
            _ => false,
        }
    }

    /// The method that PROJ uses at `place`, and where it takes it.
    fn method_at(
        &self,
        from: &Object,
        to: &Object,
        place: (f64, f64),
    ) -> Option<(Object<'_>, (f64, f64))> {
        let context = self.0.as_ptr();
        // SAFETY: the context and the objects are valid, and the area and options may be null. Each result is a new object.
        unsafe {
            let conversion = self.object(proj_create_crs_to_crs_from_pj(
                context,
                from.pointer(),
                to.pointer(),
                ptr::null_mut(),
                ptr::null(),
            ))?;
            let conversion = self.object(proj_normalize_for_visualization(
                context,
                conversion.pointer(),
            ))?;
            // Without a time, as GDAL says it.
            let start = PJ_COORD([place.0, place.1, 0.0, f64::INFINITY]);
            let PJ_COORD([x, y, ..]) = proj_trans(conversion.pointer(), FORWARD, start);
            let method = self.object(proj_trans_get_last_used_operation(conversion.pointer()))?;
            Some((method, (x, y)))
        }
    }

    fn stated_accuracy(&self, method: &Object) -> Option<f64> {
        // SAFETY: both are valid.
        let (is_guess, metres) = unsafe {
            (
                proj_coordoperation_has_ballpark_transformation(self.0.as_ptr(), method.pointer()),
                proj_coordoperation_get_accuracy(self.0.as_ptr(), method.pointer()),
            )
        };
        (is_guess == 0 && metres >= 0.0).then_some(metres)
    }

    /// The grid whose method would be the most accurate at `place`, a longitude and latitude, when that is worth having.
    fn missing_grid(
        &self,
        from: &Object,
        to: &Object,
        place: (f64, f64),
        metres: Option<f64>,
    ) -> Option<MissingGrid> {
        let context = self.0.as_ptr();
        let (x, y) = place;
        // SAFETY: the context, the objects and the search are valid. The search and the list are freed here, and each
        // object from the list is a new one.
        let methods: Vec<Object> = unsafe {
            let search =
                NonNull::new(proj_create_operation_factory_context(context, ptr::null()))?.as_ptr();
            proj_operation_factory_context_set_area_of_interest(context, search, x, y, x, y);
            proj_operation_factory_context_set_spatial_criterion(
                context,
                search,
                PARTIAL_INTERSECTION,
            );
            proj_operation_factory_context_set_grid_availability_use(
                context,
                search,
                ALSO_WITHOUT_GRIDS,
            );
            proj_operation_factory_context_set_allow_ballpark_transformations(context, search, 0);
            let list = proj_create_operations(context, from.pointer(), to.pointer(), search);
            proj_operation_factory_context_destroy(search);
            let list = NonNull::new(list)?.as_ptr();
            let methods = (0..proj_list_get_count(list))
                .filter_map(|index| self.object(proj_list_get(context, list, index)))
                .collect();
            proj_list_destroy(list);
            methods
        };
        methods
            .iter()
            .filter_map(|method| {
                let mut missing = self.grids_that_are_missing(method).into_iter();
                Some(MissingGrid {
                    name: missing.next()?,
                    others: missing.len(),
                    metres: self.stated_accuracy(method)?,
                })
            })
            .filter(|grid| metres.is_none_or(|metres| grid.metres < metres / 2.0))
            .min_by(|one, other| one.metres.total_cmp(&other.metres))
    }

    fn grids_that_are_missing(&self, method: &Object) -> Vec<String> {
        let context = self.0.as_ptr();
        // SAFETY: both are valid.
        let count = unsafe { proj_coordoperation_get_grid_used_count(context, method.pointer()) };
        let missing = (0..count).filter_map(|index| {
            let mut name = ptr::null();
            let mut is_here = 1;
            // SAFETY: what is asked for is written to `name` and `is_here`. The rest may be null. The name belongs to
            // the method, and is copied at once.
            unsafe {
                let is_known = proj_coordoperation_get_grid_used(
                    context,
                    method.pointer(),
                    index,
                    &mut name,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    &mut is_here,
                );
                (is_known != 0 && is_here == 0 && !name.is_null())
                    .then(|| printable(&CStr::from_ptr(name).to_string_lossy()))
            }
        });
        missing.collect()
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: made by `new`, and the objects made with it borrow it, so they are gone.
        unsafe { proj_context_destroy(self.0.as_ptr()) };
    }
}

/// A coordinate system, datum or method of PROJ.
struct Object<'a>(NonNull<PJ>, PhantomData<&'a Context>);

impl Object<'_> {
    fn pointer(&self) -> *mut PJ {
        self.0.as_ptr()
    }
}

impl Drop for Object<'_> {
    fn drop(&mut self) {
        // SAFETY: this is its only owner.
        unsafe { proj_destroy(self.pointer()) };
    }
}

// From proj.h of PROJ 9.9.0, which is linked for GDAL.
const NO_MESSAGES: c_int = 0;
const FORWARD: c_int = 1;
const EQUIVALENT: c_int = 1;
const PARTIAL_INTERSECTION: c_int = 1;
const ALSO_WITHOUT_GRIDS: c_int = 2;

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(clippy::upper_case_acronyms, non_camel_case_types)]
struct PJ_COORD([c_double; 4]);

macro_rules! opaque {
    ($($name:ident)*) => {$(
        #[repr(C)]
        #[allow(clippy::upper_case_acronyms, non_camel_case_types)]
        struct $name {
            _private: [u8; 0],
            _marker: PhantomData<(*mut u8, PhantomPinned)>,
        }
    )*};
}
opaque!(PJ PJ_CONTEXT PJ_AREA PJ_OBJ_LIST PJ_OPERATION_FACTORY_CONTEXT);

unsafe extern "C" {
    fn proj_context_create() -> *mut PJ_CONTEXT;
    fn proj_context_destroy(context: *mut PJ_CONTEXT) -> *mut PJ_CONTEXT;
    fn proj_log_level(context: *mut PJ_CONTEXT, level: c_int) -> c_int;
    fn proj_create(context: *mut PJ_CONTEXT, definition: *const c_char) -> *mut PJ;
    fn proj_destroy(object: *mut PJ) -> *mut PJ;
    fn proj_create_crs_to_crs_from_pj(
        context: *mut PJ_CONTEXT,
        from: *const PJ,
        to: *const PJ,
        area: *mut PJ_AREA,
        options: *const *const c_char,
    ) -> *mut PJ;
    fn proj_normalize_for_visualization(context: *mut PJ_CONTEXT, object: *const PJ) -> *mut PJ;
    fn proj_trans(object: *mut PJ, direction: c_int, coordinate: PJ_COORD) -> PJ_COORD;
    fn proj_trans_get_last_used_operation(object: *mut PJ) -> *mut PJ;
    fn proj_crs_get_geodetic_crs(context: *mut PJ_CONTEXT, crs: *const PJ) -> *mut PJ;
    fn proj_crs_get_datum_forced(context: *mut PJ_CONTEXT, crs: *const PJ) -> *mut PJ;
    fn proj_is_equivalent_to_with_ctx(
        context: *mut PJ_CONTEXT,
        one: *const PJ,
        other: *const PJ,
        criterion: c_int,
    ) -> c_int;
    fn proj_coordoperation_get_accuracy(context: *mut PJ_CONTEXT, method: *const PJ) -> c_double;
    fn proj_coordoperation_has_ballpark_transformation(
        context: *mut PJ_CONTEXT,
        method: *const PJ,
    ) -> c_int;
    fn proj_coordoperation_get_grid_used_count(
        context: *mut PJ_CONTEXT,
        method: *const PJ,
    ) -> c_int;
    fn proj_coordoperation_get_grid_used(
        context: *mut PJ_CONTEXT,
        method: *const PJ,
        index: c_int,
        short_name: *mut *const c_char,
        full_name: *mut *const c_char,
        package_name: *mut *const c_char,
        url: *mut *const c_char,
        direct_download: *mut c_int,
        open_license: *mut c_int,
        available: *mut c_int,
    ) -> c_int;
    fn proj_create_operation_factory_context(
        context: *mut PJ_CONTEXT,
        authority: *const c_char,
    ) -> *mut PJ_OPERATION_FACTORY_CONTEXT;
    fn proj_operation_factory_context_destroy(search: *mut PJ_OPERATION_FACTORY_CONTEXT);
    fn proj_operation_factory_context_set_area_of_interest(
        context: *mut PJ_CONTEXT,
        search: *mut PJ_OPERATION_FACTORY_CONTEXT,
        west: c_double,
        south: c_double,
        east: c_double,
        north: c_double,
    );
    fn proj_operation_factory_context_set_spatial_criterion(
        context: *mut PJ_CONTEXT,
        search: *mut PJ_OPERATION_FACTORY_CONTEXT,
        criterion: c_int,
    );
    fn proj_operation_factory_context_set_grid_availability_use(
        context: *mut PJ_CONTEXT,
        search: *mut PJ_OPERATION_FACTORY_CONTEXT,
        availability: c_int,
    );
    fn proj_operation_factory_context_set_allow_ballpark_transformations(
        context: *mut PJ_CONTEXT,
        search: *mut PJ_OPERATION_FACTORY_CONTEXT,
        allow: c_int,
    );
    fn proj_create_operations(
        context: *mut PJ_CONTEXT,
        from: *const PJ,
        to: *const PJ,
        search: *const PJ_OPERATION_FACTORY_CONTEXT,
    ) -> *mut PJ_OBJ_LIST;
    fn proj_list_get_count(list: *const PJ_OBJ_LIST) -> c_int;
    fn proj_list_get(context: *mut PJ_CONTEXT, list: *const PJ_OBJ_LIST, index: c_int) -> *mut PJ;
    fn proj_list_destroy(list: *mut PJ_OBJ_LIST);
}
