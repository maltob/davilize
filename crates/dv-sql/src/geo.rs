//! Geographic files (GeoJSON, GeoPackage, Shapefile, KML, FlatGeobuf), read by DuckDB's
//! `spatial` extension with `ST_Read`.
//!
//! A geo file's geometry column is always named `geom`. The view over it holds that geometry
//! as GeoJSON text, so it can be grouped, filtered, previewed and charted like any column, and
//! the map chart draws it. Calculated fields turn it back into a geometry with
//! `ST_GeomFromGeoJSON(geom)`.

use dv_core::FileFormat;

/// The geometry column `ST_Read` returns.
pub const GEOMETRY_COLUMN: &str = "geom";

/// The select list of the view over a file of `format`.
pub fn select_list(format: FileFormat) -> &'static str {
    match format {
        FileFormat::Geo => "* REPLACE (CAST(ST_AsGeoJSON(geom) AS VARCHAR) AS geom)",
        _ => "*",
    }
}

/// Spatial functions allowed in calculated fields and dataset queries, by DuckDB's
/// lowercase name. They read only their arguments.
pub const SPATIAL_FUNCTIONS: &[&str] = &[
    "st_geomfromgeojson",
    "st_geomfromtext",
    "st_asgeojson",
    "st_astext",
    "st_point",
    "st_x",
    "st_y",
    "st_centroid",
    "st_area",
    "st_area_spheroid",
    "st_length",
    "st_length_spheroid",
    "st_perimeter",
    "st_perimeter_spheroid",
    "st_distance",
    "st_distance_sphere",
    "st_distance_spheroid",
    "st_contains",
    "st_within",
    "st_intersects",
    "st_dwithin",
    "st_geometrytype",
    "st_npoints",
    "st_isvalid",
    "st_xmin",
    "st_xmax",
    "st_ymin",
    "st_ymax",
];
