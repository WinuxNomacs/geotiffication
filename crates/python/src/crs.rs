use geotiffy_core::Crs;
use pyo3::prelude::*;

use crate::failed;

/// Its name, its EPSG code and all of it as PROJJSON.
pub type Described = (String, Option<i32>, Option<String>);

pub fn describe(crs: &Crs) -> Described {
    let definition = crs.definition().ok().map(str::to_owned);
    (crs.name.clone(), crs.epsg, definition)
}

pub fn read(definition: Option<String>) -> PyResult<Option<Crs>> {
    (definition.map(|text| Crs::from_projjson(&text)).transpose()).map_err(failed)
}

#[pyfunction]
pub fn crs_from_epsg(code: u32) -> PyResult<Described> {
    Crs::from_epsg(code)
        .map(|crs| describe(&crs))
        .map_err(failed)
}

#[pyfunction]
pub fn crs_from_json(definition: &str) -> PyResult<Described> {
    Crs::from_projjson(definition)
        .map(|crs| describe(&crs))
        .map_err(failed)
}
