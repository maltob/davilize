//! World country outlines for maps: Natural Earth's Admin 0 boundaries (public domain), as
//! packaged by world-atlas (see `assets/world/README.md`). They are drawn behind maps, and a
//! country map colours the countries a column names.
//!
//! Countries are found by name ("France", "United States"), ISO 3166-1 alpha-2 ("FR") or
//! alpha-3 ("FRA") code, or numeric code ("250"), ignoring case, accents and punctuation.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::{Value, json};

static COARSE: &str = include_str!("../assets/world/countries-110m.json");
static FINE: &str = include_str!("../assets/world/countries-50m.json");

/// One country: its name in Natural Earth, ISO numeric code (when it has one) and outline as
/// a GeoJSON geometry in longitude and latitude.
pub struct Country {
    pub name: String,
    pub id: Option<String>,
    pub geometry: Value,
}

/// Countries at one level of detail, with every way of naming them.
pub struct Atlas {
    pub countries: Vec<Country>,
    keys: HashMap<String, usize>,
}

/// Coarse outlines (1:110m, 177 countries): world and continent maps.
pub fn coarse() -> &'static Atlas {
    static ATLAS: OnceLock<Atlas> = OnceLock::new();
    ATLAS.get_or_init(|| Atlas::parse(COARSE))
}

/// Finer outlines (1:50m, 241 countries and territories): maps of a region or a country.
pub fn fine() -> &'static Atlas {
    static ATLAS: OnceLock<Atlas> = OnceLock::new();
    ATLAS.get_or_init(|| Atlas::parse(FINE))
}

/// The atlas that suits a map spanning this many degrees: finer outlines when it shows less
/// than about a continent.
pub fn for_extent(lon_span: f64, lat_span: f64) -> &'static Atlas {
    if lon_span < 60.0 && lat_span < 40.0 {
        fine()
    } else {
        coarse()
    }
}

/// Lower case, accents dropped, and only letters and digits kept: "Côte d'Ivoire" becomes
/// "cotedivoire" and "Dem. Rep. Congo" becomes "demrepcongo".
fn normalize(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'ç' => 'c',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            other => other,
        })
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

impl Atlas {
    fn parse(text: &str) -> Atlas {
        let topology: Value =
            serde_json::from_str(text).expect("bundled world outlines are valid JSON");
        let arcs = decode_arcs(&topology);
        let mut countries = Vec::new();
        for g in topology["objects"]["countries"]["geometries"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let geometry = match g["type"].as_str() {
                Some("Polygon") => {
                    json!({"type": "Polygon", "coordinates": polygon(&g["arcs"], &arcs)})
                }
                Some("MultiPolygon") => {
                    let polygons: Vec<Value> = g["arcs"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|p| polygon(p, &arcs))
                        .collect();
                    json!({"type": "MultiPolygon", "coordinates": polygons})
                }
                _ => continue,
            };
            countries.push(Country {
                name: g["properties"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                id: g["id"].as_str().map(str::to_string),
                geometry,
            });
        }

        let mut keys = HashMap::new();
        let by_id: HashMap<&str, usize> = countries
            .iter()
            .enumerate()
            .rev() // the first country with an id wins (Australia over Ashmore Is., both 036)
            .filter_map(|(n, c)| c.id.as_deref().map(|id| (id, n)))
            .collect();
        for (n, c) in countries.iter().enumerate() {
            keys.insert(normalize(&c.name), n);
        }
        for line in ISO.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let mut parts = line.split('|');
            let (Some(numeric), Some(a2), Some(a3)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let Some(&n) = by_id.get(numeric) else {
                continue;
            };
            keys.insert(numeric.to_string(), n);
            keys.insert(numeric.trim_start_matches('0').to_string(), n);
            // Two-letter codes only match a value that is exactly two letters, so "N/A" is
            // not Namibia.
            keys.insert(format!("a2:{}", a2.to_ascii_lowercase()), n);
            keys.insert(a3.to_ascii_lowercase(), n);
            for alias in parts {
                keys.entry(normalize(alias)).or_insert(n);
            }
        }
        // Natural Earth names some places without an ISO code.
        for (alias, name) in [("kosovo", "Kosovo"), ("a2:xk", "Kosovo"), ("xkx", "Kosovo")] {
            if let Some(&n) = keys.get(&normalize(name)) {
                keys.entry(alias.to_string()).or_insert(n);
            }
        }
        Atlas { countries, keys }
    }

    /// The country a value names, if any.
    pub fn find(&self, value: &str) -> Option<&Country> {
        let trimmed = value.trim();
        if trimmed.len() == 2
            && trimmed.chars().all(|c| c.is_ascii_alphabetic())
            && let Some(&n) = self
                .keys
                .get(&format!("a2:{}", trimmed.to_ascii_lowercase()))
        {
            return Some(&self.countries[n]);
        }
        let key = normalize(trimmed);
        if key.is_empty() {
            return None;
        }
        self.keys.get(&key).map(|&n| &self.countries[n])
    }
}

/// The TopoJSON text of an atlas, for charts that draw it in the browser.
pub fn topology(atlas: &Atlas) -> &'static str {
    if std::ptr::eq(atlas, fine()) {
        FINE
    } else {
        COARSE
    }
}

/// A row's shape: GeoJSON text as it comes from a geo file, or a country's outline when the
/// text names one (looked up in `atlas`, then in the finer one, which has small countries).
pub fn shape_of(text: &str, atlas: &Atlas) -> Option<Value> {
    let text = text.trim();
    if text.starts_with('{') {
        return serde_json::from_str(text).ok();
    }
    atlas
        .find(text)
        .or_else(|| fine().find(text))
        .map(|c| c.geometry.clone())
}

static REGIONS: &str = include_str!("../assets/world/regions-50m.json");

/// A state or province: Natural Earth's 1:50m admin-1 areas, which cover the United States,
/// Canada, Australia, Brazil, China, India, Indonesia, Russia and South Africa.
pub struct Region {
    pub name: String,
    /// ISO 3166-2, e.g. "US-CA".
    pub code: String,
    /// The short code used locally, e.g. "CA" for California.
    pub postal: String,
    /// ISO 3166-1 alpha-3 of the country, e.g. "USA".
    pub country: String,
    pub geometry: Value,
}

/// States and provinces, found by name or code.
pub struct Regions {
    pub regions: Vec<Region>,
    keys: HashMap<String, Vec<usize>>,
}

/// Countries whose short codes win when a code is used in several ("WA" is Washington before
/// Western Australia), unless the column's other values point elsewhere.
const REGION_PRIORITY: [&str; 9] = [
    "USA", "CAN", "AUS", "BRA", "IND", "CHN", "ZAF", "IDN", "RUS",
];

pub fn regions() -> &'static Regions {
    static REG: OnceLock<Regions> = OnceLock::new();
    REG.get_or_init(|| {
        let data: Value = serde_json::from_str(REGIONS).expect("bundled regions are valid JSON");
        let mut regions = Vec::new();
        let mut keys: HashMap<String, Vec<usize>> = HashMap::new();
        for r in data["regions"].as_array().into_iter().flatten() {
            let text = |k: &str| r[k].as_str().unwrap_or_default().to_string();
            let n = regions.len();
            let region = Region {
                name: text("name"),
                code: text("code"),
                postal: text("postal"),
                country: text("country"),
                geometry: r["geometry"].clone(),
            };
            let mut names = vec![
                normalize(&region.name),
                format!("code:{}", normalize(&region.code)),
            ];
            for alt in r["alt"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                names.push(normalize(alt));
            }
            if !region.postal.is_empty() {
                names.push(format!("postal:{}", region.postal.to_ascii_lowercase()));
            }
            for key in names.into_iter().filter(|k| !k.is_empty()) {
                let list = keys.entry(key).or_default();
                if !list.contains(&n) {
                    list.push(n);
                }
            }
            regions.push(region);
        }
        Regions { regions, keys }
    })
}

impl Regions {
    /// The region a value names: a name ("California"), an ISO 3166-2 code ("US-CA") or a
    /// short code ("CA"). When several countries use it, `country` (alpha-3) is preferred.
    pub fn find(&self, value: &str, country: Option<&str>) -> Option<&Region> {
        let trimmed = value.trim();
        let candidates = if trimmed.contains('-') && trimmed.len() <= 7 {
            self.keys.get(&format!("code:{}", normalize(trimmed)))
        } else if (2..=3).contains(&trimmed.len())
            && trimmed.chars().all(|c| c.is_ascii_alphanumeric())
        {
            self.keys
                .get(&format!("postal:{}", trimmed.to_ascii_lowercase()))
        } else {
            None
        }
        .or_else(|| self.keys.get(&normalize(trimmed)))?;
        let rank = |&&n: &&usize| {
            let c = self.regions[n].country.as_str();
            let preferred = country.is_some_and(|p| p == c);
            let order = REGION_PRIORITY.iter().position(|&p| p == c).unwrap_or(99);
            (!preferred, order)
        };
        candidates
            .iter()
            .min_by_key(rank)
            .map(|&n| &self.regions[n])
    }
}

/// What a map column's values name, decided once from all of them: GeoJSON shapes,
/// countries, or states and provinces (whichever more of the values match, and for regions
/// the country most of them are in).
pub enum Places {
    GeoJson,
    Countries,
    Regions { country: Option<String> },
}

impl Places {
    pub fn of<'a>(values: impl IntoIterator<Item = &'a str>) -> Places {
        let (mut countries, mut regions) = (0usize, 0usize);
        let mut by_country: HashMap<String, usize> = HashMap::new();
        for value in values.into_iter().take(2000) {
            let value = value.trim();
            if value.starts_with('{') {
                return Places::GeoJson;
            }
            if fine().find(value).is_some() {
                countries += 1;
            }
            if let Some(r) = self::regions().find(value, None) {
                regions += 1;
                // Codes shared by several countries do not say which country.
                if value.len() > 3 {
                    *by_country.entry(r.country.clone()).or_default() += 1;
                }
            }
        }
        if regions > countries {
            let country = by_country
                .into_iter()
                .max_by_key(|(_, n)| *n)
                .map(|(c, _)| c);
            Places::Regions { country }
        } else {
            Places::Countries
        }
    }

    /// What a table's column names; `index` is the column.
    pub fn of_column(table: &crate::table::Table, index: Option<usize>) -> Places {
        let texts: Vec<String> = table
            .rows
            .iter()
            .filter_map(|row| match row.get(index?)? {
                crate::table::Cell::Text(t) => Some(t.clone()),
                _ => None,
            })
            .collect();
        Places::of(texts.iter().map(String::as_str))
    }

    /// A value's shape, with countries drawn from `atlas`.
    pub fn shape(&self, text: &str, atlas: &Atlas) -> Option<Value> {
        let text = text.trim();
        match self {
            Places::GeoJson => serde_json::from_str(text).ok(),
            Places::Countries => shape_of(text, atlas),
            Places::Regions { country } => regions()
                .find(text, country.as_deref())
                .map(|r| r.geometry.clone()),
        }
    }

    /// Whether values are countries or regions, whose outlying parts (French Guiana, Alaska's
    /// islands) are left out of the view.
    pub fn named(&self) -> bool {
        !matches!(self, Places::GeoJson)
    }
}

/// The longitude and latitude a map's data covers.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}

impl Bounds {
    pub fn empty() -> Bounds {
        Bounds {
            west: f64::MAX,
            south: f64::MAX,
            east: f64::MIN,
            north: f64::MIN,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.west > self.east
    }

    pub fn add(&mut self, lon: f64, lat: f64) {
        if lon.is_finite() && lat.is_finite() {
            self.west = self.west.min(lon);
            self.east = self.east.max(lon);
            self.south = self.south.min(lat);
            self.north = self.north.max(lat);
        }
    }

    /// Adds every position of a GeoJSON geometry, Feature or collection.
    pub fn add_geojson(&mut self, value: &Value) {
        match value {
            Value::Array(items) => {
                if let [Value::Number(x), Value::Number(y), ..] = items.as_slice() {
                    self.add(
                        x.as_f64().unwrap_or(f64::NAN),
                        y.as_f64().unwrap_or(f64::NAN),
                    );
                } else {
                    items.iter().for_each(|v| self.add_geojson(v));
                }
            }
            Value::Object(map) => {
                for key in ["coordinates", "geometry", "geometries", "features"] {
                    if let Some(v) = map.get(key) {
                        self.add_geojson(v);
                    }
                }
            }
            _ => {}
        }
    }

    /// Adds a shape, but only the largest part of a country: France's mainland, without
    /// French Guiana, so a map of Europe stays on Europe.
    pub fn add_main_part(&mut self, geometry: &Value) {
        if geometry["type"] != "MultiPolygon" {
            return self.add_geojson(geometry);
        }
        let area = |polygon: &Value| {
            let ring = polygon[0].as_array().cloned().unwrap_or_default();
            ring.windows(2)
                .map(|w| {
                    let (x0, y0) = (
                        w[0][0].as_f64().unwrap_or(0.0),
                        w[0][1].as_f64().unwrap_or(0.0),
                    );
                    let (x1, y1) = (
                        w[1][0].as_f64().unwrap_or(0.0),
                        w[1][1].as_f64().unwrap_or(0.0),
                    );
                    x0 * y1 - x1 * y0
                })
                .sum::<f64>()
                .abs()
        };
        let largest = geometry["coordinates"]
            .as_array()
            .into_iter()
            .flatten()
            .max_by(|a, b| area(a).total_cmp(&area(b)));
        if let Some(polygon) = largest {
            self.add_geojson(polygon);
        }
    }

    /// The outlines that suit this view: finer ones for less than about a continent.
    pub fn atlas(&self) -> &'static Atlas {
        if self.is_empty() {
            coarse()
        } else {
            for_extent(self.east - self.west, self.north - self.south)
        }
    }

    /// The area a map shows: these bounds with a margin (wider around a single point), kept
    /// within the latitudes Mercator can draw.
    pub fn padded(&self) -> Bounds {
        let pad_x = ((self.east - self.west) * 0.08).max(2.0);
        let pad_y = ((self.north - self.south) * 0.08).max(2.0);
        Bounds {
            west: (self.west - pad_x).max(-180.0),
            east: (self.east + pad_x).min(180.0),
            south: (self.south - pad_y).max(-80.0),
            north: (self.north + pad_y).min(84.0),
        }
    }

    /// The bounds as GeoJSON points along their edges, for fitting a projection to. (A
    /// rectangle would not do: on a sphere, an edge longer than 180° goes the other way.)
    pub fn feature(&self) -> Value {
        let mut points = Vec::new();
        for i in 0..=8 {
            let t = f64::from(i) / 8.0;
            let lon = self.west + (self.east - self.west) * t;
            let lat = self.south + (self.north - self.south) * t;
            points.extend([
                [lon, self.south],
                [lon, self.north],
                [self.west, lat],
                [self.east, lat],
            ]);
        }
        json!({"type": "Feature", "properties": {}, "geometry": {"type": "MultiPoint", "coordinates": points}})
    }
}

/// The arcs as absolute longitude and latitude: TopoJSON stores them quantized, each point
/// as the difference from the one before.
fn decode_arcs(topology: &Value) -> Vec<Vec<[f64; 2]>> {
    let scale = &topology["transform"]["scale"];
    let translate = &topology["transform"]["translate"];
    let (sx, sy) = (
        scale[0].as_f64().unwrap_or(1.0),
        scale[1].as_f64().unwrap_or(1.0),
    );
    let (tx, ty) = (
        translate[0].as_f64().unwrap_or(0.0),
        translate[1].as_f64().unwrap_or(0.0),
    );
    topology["arcs"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|arc| {
            let (mut x, mut y) = (0.0, 0.0);
            arc.as_array()
                .into_iter()
                .flatten()
                .map(|p| {
                    x += p[0].as_f64().unwrap_or(0.0);
                    y += p[1].as_f64().unwrap_or(0.0);
                    [x * sx + tx, y * sy + ty]
                })
                .collect()
        })
        .collect()
}

/// A polygon's rings from arc indexes; a negative index ~i is arc i reversed.
fn polygon(rings: &Value, arcs: &[Vec<[f64; 2]>]) -> Value {
    let rings: Vec<Value> = rings
        .as_array()
        .into_iter()
        .flatten()
        .map(|ring| {
            let mut points: Vec<[f64; 2]> = Vec::new();
            for index in ring
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_i64)
            {
                let (arc, reversed) = if index < 0 {
                    ((!index) as usize, true)
                } else {
                    (index as usize, false)
                };
                let Some(arc) = arcs.get(arc) else { continue };
                let mut part = arc.clone();
                if reversed {
                    part.reverse();
                }
                // Arcs share their end points: skip the first point after the first arc.
                let skip = usize::from(!points.is_empty());
                points.extend(part.into_iter().skip(skip));
            }
            json!(points)
        })
        .collect();
    Value::Array(rings)
}

/// ISO 3166-1: numeric, alpha-2, alpha-3, then other common names.
const ISO: &str = "
004|AF|AFG|Afghanistan
008|AL|ALB|Albania
010|AQ|ATA|Antarctica
012|DZ|DZA|Algeria
016|AS|ASM|American Samoa
020|AD|AND|Andorra
024|AO|AGO|Angola
028|AG|ATG|Antigua and Barbuda
031|AZ|AZE|Azerbaijan
032|AR|ARG|Argentina
036|AU|AUS|Australia
040|AT|AUT|Austria
044|BS|BHS|Bahamas|The Bahamas
048|BH|BHR|Bahrain
050|BD|BGD|Bangladesh
051|AM|ARM|Armenia
052|BB|BRB|Barbados
056|BE|BEL|Belgium
060|BM|BMU|Bermuda
064|BT|BTN|Bhutan
068|BO|BOL|Bolivia|Plurinational State of Bolivia
070|BA|BIH|Bosnia and Herzegovina|Bosnia
072|BW|BWA|Botswana
076|BR|BRA|Brazil|Brasil
084|BZ|BLZ|Belize
086|IO|IOT|British Indian Ocean Territory
090|SB|SLB|Solomon Islands
092|VG|VGB|British Virgin Islands|Virgin Islands British
096|BN|BRN|Brunei|Brunei Darussalam
100|BG|BGR|Bulgaria
104|MM|MMR|Myanmar|Burma
108|BI|BDI|Burundi
112|BY|BLR|Belarus
116|KH|KHM|Cambodia
120|CM|CMR|Cameroon
124|CA|CAN|Canada
132|CV|CPV|Cabo Verde|Cape Verde
136|KY|CYM|Cayman Islands
140|CF|CAF|Central African Republic
144|LK|LKA|Sri Lanka
148|TD|TCD|Chad
152|CL|CHL|Chile
156|CN|CHN|China|People's Republic of China|PRC
158|TW|TWN|Taiwan
170|CO|COL|Colombia
174|KM|COM|Comoros
178|CG|COG|Congo|Republic of the Congo|Congo-Brazzaville
180|CD|COD|Democratic Republic of the Congo|DR Congo|DRC|Congo-Kinshasa
184|CK|COK|Cook Islands
188|CR|CRI|Costa Rica
191|HR|HRV|Croatia
192|CU|CUB|Cuba
196|CY|CYP|Cyprus
203|CZ|CZE|Czech Republic|Czechia
204|BJ|BEN|Benin
208|DK|DNK|Denmark
212|DM|DMA|Dominica
214|DO|DOM|Dominican Republic
218|EC|ECU|Ecuador
222|SV|SLV|El Salvador
226|GQ|GNQ|Equatorial Guinea
231|ET|ETH|Ethiopia
232|ER|ERI|Eritrea
233|EE|EST|Estonia
234|FO|FRO|Faroe Islands
238|FK|FLK|Falkland Islands
239|GS|SGS|South Georgia and the South Sandwich Islands
242|FJ|FJI|Fiji
246|FI|FIN|Finland
248|AX|ALA|Aland Islands
250|FR|FRA|France
258|PF|PYF|French Polynesia
260|TF|ATF|French Southern and Antarctic Lands|French Southern Territories
262|DJ|DJI|Djibouti
266|GA|GAB|Gabon
268|GE|GEO|Georgia
270|GM|GMB|Gambia|The Gambia
275|PS|PSE|Palestine|State of Palestine
276|DE|DEU|Germany|Deutschland
288|GH|GHA|Ghana
296|KI|KIR|Kiribati
300|GR|GRC|Greece
304|GL|GRL|Greenland
308|GD|GRD|Grenada
316|GU|GUM|Guam
320|GT|GTM|Guatemala
324|GN|GIN|Guinea
328|GY|GUY|Guyana
332|HT|HTI|Haiti
334|HM|HMD|Heard Island and McDonald Islands
336|VA|VAT|Vatican City|Holy See
340|HN|HND|Honduras
344|HK|HKG|Hong Kong
348|HU|HUN|Hungary
352|IS|ISL|Iceland
356|IN|IND|India
360|ID|IDN|Indonesia
364|IR|IRN|Iran|Islamic Republic of Iran
368|IQ|IRQ|Iraq
372|IE|IRL|Ireland
376|IL|ISR|Israel
380|IT|ITA|Italy
384|CI|CIV|Ivory Coast|Cote d'Ivoire
388|JM|JAM|Jamaica
392|JP|JPN|Japan
398|KZ|KAZ|Kazakhstan
400|JO|JOR|Jordan
404|KE|KEN|Kenya
408|KP|PRK|North Korea|Democratic People's Republic of Korea|DPRK
410|KR|KOR|South Korea|Republic of Korea|Korea
414|KW|KWT|Kuwait
417|KG|KGZ|Kyrgyzstan
418|LA|LAO|Laos|Lao People's Democratic Republic|Lao PDR
422|LB|LBN|Lebanon
426|LS|LSO|Lesotho
428|LV|LVA|Latvia
430|LR|LBR|Liberia
434|LY|LBY|Libya
438|LI|LIE|Liechtenstein
440|LT|LTU|Lithuania
442|LU|LUX|Luxembourg
446|MO|MAC|Macao|Macau
450|MG|MDG|Madagascar
454|MW|MWI|Malawi
458|MY|MYS|Malaysia
462|MV|MDV|Maldives
466|ML|MLI|Mali
470|MT|MLT|Malta
478|MR|MRT|Mauritania
480|MU|MUS|Mauritius
484|MX|MEX|Mexico
492|MC|MCO|Monaco
496|MN|MNG|Mongolia
498|MD|MDA|Moldova|Republic of Moldova
499|ME|MNE|Montenegro
500|MS|MSR|Montserrat
504|MA|MAR|Morocco
508|MZ|MOZ|Mozambique
512|OM|OMN|Oman
516|NA|NAM|Namibia
520|NR|NRU|Nauru
524|NP|NPL|Nepal
528|NL|NLD|Netherlands|Holland|The Netherlands
531|CW|CUW|Curacao
533|AW|ABW|Aruba
534|SX|SXM|Sint Maarten
540|NC|NCL|New Caledonia
548|VU|VUT|Vanuatu
554|NZ|NZL|New Zealand
558|NI|NIC|Nicaragua
562|NE|NER|Niger
566|NG|NGA|Nigeria
570|NU|NIU|Niue
574|NF|NFK|Norfolk Island
578|NO|NOR|Norway
580|MP|MNP|Northern Mariana Islands
583|FM|FSM|Micronesia|Federated States of Micronesia
584|MH|MHL|Marshall Islands
585|PW|PLW|Palau
586|PK|PAK|Pakistan
591|PA|PAN|Panama
598|PG|PNG|Papua New Guinea
600|PY|PRY|Paraguay
604|PE|PER|Peru
608|PH|PHL|Philippines
612|PN|PCN|Pitcairn Islands|Pitcairn
616|PL|POL|Poland
620|PT|PRT|Portugal
624|GW|GNB|Guinea-Bissau
626|TL|TLS|Timor-Leste|East Timor
630|PR|PRI|Puerto Rico
634|QA|QAT|Qatar
642|RO|ROU|Romania
643|RU|RUS|Russia|Russian Federation
646|RW|RWA|Rwanda
652|BL|BLM|Saint Barthelemy
654|SH|SHN|Saint Helena
659|KN|KNA|Saint Kitts and Nevis
660|AI|AIA|Anguilla
662|LC|LCA|Saint Lucia
663|MF|MAF|Saint Martin
666|PM|SPM|Saint Pierre and Miquelon
670|VC|VCT|Saint Vincent and the Grenadines
674|SM|SMR|San Marino
678|ST|STP|Sao Tome and Principe
682|SA|SAU|Saudi Arabia
686|SN|SEN|Senegal
688|RS|SRB|Serbia
690|SC|SYC|Seychelles
694|SL|SLE|Sierra Leone
702|SG|SGP|Singapore
703|SK|SVK|Slovakia
704|VN|VNM|Vietnam|Viet Nam
705|SI|SVN|Slovenia
706|SO|SOM|Somalia
710|ZA|ZAF|South Africa
716|ZW|ZWE|Zimbabwe
724|ES|ESP|Spain|Espana
728|SS|SSD|South Sudan
729|SD|SDN|Sudan
732|EH|ESH|Western Sahara
740|SR|SUR|Suriname
748|SZ|SWZ|Eswatini|Swaziland
752|SE|SWE|Sweden
756|CH|CHE|Switzerland
760|SY|SYR|Syria|Syrian Arab Republic
762|TJ|TJK|Tajikistan
764|TH|THA|Thailand
768|TG|TGO|Togo
776|TO|TON|Tonga
780|TT|TTO|Trinidad and Tobago
784|AE|ARE|United Arab Emirates|UAE
788|TN|TUN|Tunisia
792|TR|TUR|Turkey|Turkiye
795|TM|TKM|Turkmenistan
796|TC|TCA|Turks and Caicos Islands
800|UG|UGA|Uganda
804|UA|UKR|Ukraine
807|MK|MKD|North Macedonia|Macedonia
818|EG|EGY|Egypt
826|GB|GBR|United Kingdom|UK|Great Britain|Britain
831|GG|GGY|Guernsey
832|JE|JEY|Jersey
833|IM|IMN|Isle of Man
834|TZ|TZA|Tanzania|United Republic of Tanzania
840|US|USA|United States|United States of America
850|VI|VIR|United States Virgin Islands|US Virgin Islands
854|BF|BFA|Burkina Faso
858|UY|URY|Uruguay
862|VE|VEN|Venezuela
876|WF|WLF|Wallis and Futuna
882|WS|WSM|Samoa
887|YE|YEM|Yemen
894|ZM|ZMB|Zambia
";
