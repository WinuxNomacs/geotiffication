use std::process::ExitCode;

fn main() -> ExitCode {
    println!("GDAL {}", geotiffication_core::engine_version());
    match geotiffication_core::transform_point(4326, 32631, 3.0, 45.0) {
        Ok((x, y)) => {
            println!("EPSG:4326 (3, 45) -> EPSG:32631 ({x:.4}, {y:.4})");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
