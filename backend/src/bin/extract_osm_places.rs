use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;

use clap::Parser;
use osmpbf::{Element, ElementReader};
use rustc_hash::{FxHashMap, FxHashSet};

#[derive(Parser, Debug)]
#[command(name = "extract_osm_places")]
struct Args {
    #[arg(long)]
    input: PathBuf,

    #[arg(long)]
    output: PathBuf,

    #[arg(long)]
    region: String,

    #[arg(long, allow_hyphen_values = true)]
    min_lat: f64,

    #[arg(long, allow_hyphen_values = true)]
    max_lat: f64,

    #[arg(long, allow_hyphen_values = true)]
    min_lon: f64,

    #[arg(long, allow_hyphen_values = true)]
    max_lon: f64,

    #[arg(long, default_value_t = false)]
    append: bool,
}

#[derive(Debug, Clone)]
struct RawPlace {
    name: String,
    category: &'static str,
    locality: String,
    lat: f64,
    lon: f64,
    importance: u16,
}

#[derive(Debug, Clone)]
struct PendingWay {
    name: String,
    category: &'static str,
    locality: String,
    importance: u16,
    node_refs: Vec<i64>,
}

fn classify_tags<'a, I>(tags: I) -> Option<(String, &'static str, String, u16)>
where
    I: Iterator<Item = (&'a str, &'a str)>,
{
    let mut name: Option<&str> = None;
    let mut place_val: Option<&str> = None;
    let mut shop_val: Option<&str> = None;
    let mut amenity_val: Option<&str> = None;
    let mut tourism_val: Option<&str> = None;
    let mut leisure_val: Option<&str> = None;
    let mut historic_val: Option<&str> = None;
    let mut aeroway_val: Option<&str> = None;
    let mut city: Option<&str> = None;
    let mut suburb: Option<&str> = None;
    let mut street: Option<&str> = None;
    let mut housenumber: Option<&str> = None;
    let mut has_wikidata = false;
    let mut has_wikipedia = false;
    let mut population: u32 = 0;

    for (k, v) in tags {
        match k {
            "name" => name = Some(v),
            "place" => place_val = Some(v),
            "shop" => shop_val = Some(v),
            "amenity" => amenity_val = Some(v),
            "tourism" => tourism_val = Some(v),
            "leisure" => leisure_val = Some(v),
            "historic" => historic_val = Some(v),
            "aeroway" => aeroway_val = Some(v),
            "addr:city" => city = Some(v),
            "addr:suburb" | "addr:district" | "addr:neighbourhood" => {
                if suburb.is_none() {
                    suburb = Some(v);
                }
            }
            "addr:street" => street = Some(v),
            "addr:housenumber" => housenumber = Some(v),
            "wikidata" => has_wikidata = true,
            "wikipedia" => has_wikipedia = true,
            "population" => {
                if let Ok(p) = v.replace([' ', ',', '.'], "").parse::<u32>() {
                    population = p;
                }
            }
            _ => {}
        }
    }

    let raw_name = name?.trim();
    if raw_name.len() < 2 || raw_name.len() > 120 {
        return None;
    }

    let (category, base_imp): (&'static str, u16) = if let Some(p) = place_val {
        match p {
            "city" => ("city", 98),
            "town" => ("town", 90),
            "borough" => ("borough", 92),
            "suburb" => ("neighborhood", 88),
            "quarter" => ("neighborhood", 85),
            "neighbourhood" | "neighborhood" => ("neighborhood", 82),
            "village" => ("village", 76),
            "hamlet" => ("village", 60),
            "island" => ("landmark", 74),
            "square" => ("landmark", 72),
            _ => return None,
        }
    } else if aeroway_val == Some("aerodrome") || aeroway_val == Some("terminal") {
        ("airport", 94)
    } else if let Some(s) = shop_val {
        match s {
            "mall" | "department_store" => ("mall", 80),
            "supermarket" => ("supermarket", 74),
            "wholesale" | "hypermarket" => ("supermarket", 74),
            "convenience" | "greengrocer" | "bakery" | "butcher" | "deli" => ("food_store", 56),
            "chemist" | "pharmacy" => ("pharmacy", 62),
            "books" | "electronics" | "hardware" | "doityourself" | "furniture" | "clothes"
            | "shoes" | "sports" | "outdoor" | "bicycle" | "alcohol" | "wine" | "beverages"
            | "toys" | "gift" | "jewelry" | "cosmetics" | "optician" | "mobile_phone"
            | "computer" | "variety_store" | "florist" | "pet" | "music" | "stationery"
            | "confectionery" | "chocolate" | "cheese" | "coffee" | "tea" | "general" => {
                ("store", 54)
            }
            "vacant" | "no" => return None,
            _ => ("store", 46),
        }
    } else if let Some(a) = amenity_val {
        match a {
            "university" => ("university", 88),
            "college" => ("university", 76),
            "hospital" => ("hospital", 86),
            "clinic" => ("hospital", 64),
            "pharmacy" => ("pharmacy", 62),
            "library" => ("library", 70),
            "theatre" | "cinema" | "arts_centre" | "concert_hall" | "music_venue" => {
                ("culture", 72)
            }
            "marketplace" => ("market", 76),
            "townhall" | "courthouse" => ("civic", 74),
            "restaurant" => ("restaurant", 54),
            "cafe" => ("cafe", 54),
            "bar" | "pub" | "biergarten" => ("bar", 50),
            "fast_food" | "ice_cream" => ("food", 48),
            "school" => ("school", 56),
            "bank" => ("bank", 48),
            "post_office" => ("service", 54),
            "community_centre" | "conference_centre" | "events_venue" => ("venue", 66),
            "place_of_worship" => ("landmark", 58),
            "ferry_terminal" | "bus_station" => ("transit", 65),
            _ => return None,
        }
    } else if let Some(t) = tourism_val {
        match t {
            "museum" | "gallery" => ("museum", 82),
            "attraction" | "theme_park" | "zoo" | "aquarium" => ("landmark", 84),
            "viewpoint" => ("landmark", 68),
            "hotel" => ("hotel", 66),
            "hostel" | "motel" => ("hotel", 54),
            _ => return None,
        }
    } else if let Some(l) = leisure_val {
        match l {
            "park" => ("park", 76),
            "garden" | "nature_reserve" => ("park", 70),
            "stadium" | "sports_centre" | "ice_rink" | "swimming_pool" | "water_park" => {
                ("sports", 72)
            }
            "marina" | "beach_resort" => ("park", 64),
            _ => return None,
        }
    } else if let Some(h) = historic_val {
        match h {
            "castle" | "monument" | "fort" | "citadel" | "ruins" | "palace" | "cathedral" => {
                ("landmark", 78)
            }
            _ => return None,
        }
    } else {
        return None;
    };

    let mut importance = base_imp;
    if has_wikipedia {
        importance = importance.saturating_add(12);
    } else if has_wikidata {
        importance = importance.saturating_add(7);
    }
    if population >= 100_000 {
        importance = importance.saturating_add(15);
    } else if population >= 20_000 {
        importance = importance.saturating_add(8);
    } else if population >= 5_000 {
        importance = importance.saturating_add(4);
    }
    importance = importance.min(120);

    let mut loc_parts: Vec<String> = Vec::with_capacity(3);
    if let Some(st) = street.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(hn) = housenumber.map(str::trim).filter(|s| !s.is_empty()) {
            loc_parts.push(format!("{hn} {st}"));
        } else {
            loc_parts.push(st.to_string());
        }
    }
    if let Some(sb) = suburb.map(str::trim).filter(|s| !s.is_empty()) {
        if sb != raw_name {
            loc_parts.push(sb.to_string());
        }
    }
    if let Some(ct) = city.map(str::trim).filter(|s| !s.is_empty()) {
        if ct != raw_name && !loc_parts.iter().any(|p| p == ct) {
            loc_parts.push(ct.to_string());
        }
    }
    let locality = loc_parts.join(", ");

    Some((raw_name.to_string(), category, locality, importance))
}

fn csv_escape(s: &str) -> String {
    let cleaned = s.replace(['\r', '\n'], " ");
    if cleaned.contains(',') || cleaned.contains('"') {
        format!("\"{}\"", cleaned.replace('"', "\"\""))
    } else {
        cleaned
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let min_lat = args.min_lat;
    let max_lat = args.max_lat;
    let min_lon = args.min_lon;
    let max_lon = args.max_lon;

    let reader = ElementReader::from_path(&args.input)?;
    let (mut places, pending_ways): (Vec<RawPlace>, Vec<PendingWay>) = reader.par_map_reduce(
        |element| {
            let mut local_places = Vec::new();
            let mut local_ways = Vec::new();
            match element {
                Element::Node(node) => {
                    let lat = node.lat();
                    let lon = node.lon();
                    if lat >= min_lat && lat <= max_lat && lon >= min_lon && lon <= max_lon {
                        if let Some((name, category, locality, importance)) =
                            classify_tags(node.tags())
                        {
                            local_places.push(RawPlace {
                                name,
                                category,
                                locality,
                                lat,
                                lon,
                                importance,
                            });
                        }
                    }
                }
                Element::DenseNode(node) => {
                    let lat = node.lat();
                    let lon = node.lon();
                    if lat >= min_lat && lat <= max_lat && lon >= min_lon && lon <= max_lon {
                        if let Some((name, category, locality, importance)) =
                            classify_tags(node.tags())
                        {
                            local_places.push(RawPlace {
                                name,
                                category,
                                locality,
                                lat,
                                lon,
                                importance,
                            });
                        }
                    }
                }
                Element::Way(way) => {
                    if let Some((name, category, locality, importance)) = classify_tags(way.tags())
                    {
                        let refs: Vec<i64> = way.refs().step_by(2).take(16).collect();
                        if !refs.is_empty() {
                            local_ways.push(PendingWay {
                                name,
                                category,
                                locality,
                                importance,
                                node_refs: refs,
                            });
                        }
                    }
                }
                Element::Relation(_) => {}
            }
            (local_places, local_ways)
        },
        || (Vec::new(), Vec::new()),
        |mut a, mut b| {
            a.0.append(&mut b.0);
            a.1.append(&mut b.1);
            a
        },
    )?;

    if !pending_ways.is_empty() {
        let mut needed: FxHashSet<i64> = FxHashSet::default();
        for w in &pending_ways {
            for &nid in &w.node_refs {
                needed.insert(nid);
            }
        }
        let reader2 = ElementReader::from_path(&args.input)?;
        let coords: FxHashMap<i64, (f64, f64)> = reader2.par_map_reduce(
            |element| {
                let mut m = FxHashMap::default();
                match element {
                    Element::Node(node) => {
                        let id = node.id();
                        if needed.contains(&id) {
                            let lat = node.lat();
                            let lon = node.lon();
                            if lat >= min_lat && lat <= max_lat && lon >= min_lon && lon <= max_lon
                            {
                                m.insert(id, (lat, lon));
                            }
                        }
                    }
                    Element::DenseNode(node) => {
                        let id = node.id();
                        if needed.contains(&id) {
                            let lat = node.lat();
                            let lon = node.lon();
                            if lat >= min_lat && lat <= max_lat && lon >= min_lon && lon <= max_lon
                            {
                                m.insert(id, (lat, lon));
                            }
                        }
                    }
                    _ => {}
                }
                m
            },
            FxHashMap::default,
            |mut a, b| {
                a.extend(b);
                a
            },
        )?;

        for w in pending_ways {
            let mut sum_lat = 0.0;
            let mut sum_lon = 0.0;
            let mut cnt = 0usize;
            for nid in w.node_refs {
                if let Some(&(lat, lon)) = coords.get(&nid) {
                    sum_lat += lat;
                    sum_lon += lon;
                    cnt += 1;
                }
            }
            if cnt > 0 {
                places.push(RawPlace {
                    name: w.name,
                    category: w.category,
                    locality: w.locality,
                    lat: sum_lat / cnt as f64,
                    lon: sum_lon / cnt as f64,
                    importance: w.importance,
                });
            }
        }
    }

    let anchors: Vec<(f64, f64, String, u8)> = places
        .iter()
        .filter(|p| {
            matches!(
                p.category,
                "neighborhood" | "borough" | "town" | "city" | "village"
            )
        })
        .map(|p| {
            let tier = match p.category {
                "neighborhood" => 0,
                "borough" => 1,
                "town" | "village" => 2,
                _ => 3,
            };
            (p.lat, p.lon, p.name.clone(), tier)
        })
        .collect();

    if !anchors.is_empty() {
        let mut grid: FxHashMap<(i32, i32), Vec<usize>> = FxHashMap::default();
        for (idx, a) in anchors.iter().enumerate() {
            let cell = ((a.0 * 20.0).floor() as i32, (a.1 * 20.0).floor() as i32);
            grid.entry(cell).or_default().push(idx);
        }
        for p in &mut places {
            if !p.locality.is_empty()
                || matches!(p.category, "city" | "town" | "borough" | "village")
            {
                continue;
            }
            let cx = (p.lat * 20.0).floor() as i32;
            let cy = (p.lon * 20.0).floor() as i32;
            let mut best: Option<(f64, &str)> = None;
            for dx in -2..=2 {
                for dy in -2..=2 {
                    if let Some(bucket) = grid.get(&(cx + dx, cy + dy)) {
                        for &aidx in bucket {
                            let a = &anchors[aidx];
                            if a.2 == p.name {
                                continue;
                            }
                            if p.category == "neighborhood" && a.3 == 0 {
                                continue;
                            }
                            let dlat = (p.lat - a.0) * 111.132;
                            let dlon = (p.lon - a.1) * 111.32 * p.lat.to_radians().cos();
                            let dist_km = dlat.hypot(dlon);
                            let weighted = dist_km + (a.3 as f64) * 0.45;
                            let max_km = if p.category == "neighborhood" { 16.0 } else { 8.0 };
                            if dist_km <= max_km && best.map_or(true, |b| weighted < b.0) {
                                best = Some((weighted, a.2.as_str()));
                            }
                        }
                    }
                }
            }
            if let Some((_, loc)) = best {
                p.locality = loc.to_string();
            }
        }
    }

    places.sort_by(|a, b| {
        b.importance
            .cmp(&a.importance)
            .then_with(|| a.name.cmp(&b.name))
    });

    let mut dedup: FxHashSet<(String, &'static str, i32, i32)> = FxHashSet::default();
    let mut final_places: Vec<RawPlace> = Vec::with_capacity(places.len());
    for p in places {
        let cell_lat = (p.lat * 200.0).round() as i32;
        let cell_lon = (p.lon * 200.0).round() as i32;
        let key = (p.name.to_lowercase(), p.category, cell_lat, cell_lon);
        if dedup.insert(key) {
            final_places.push(p);
        }
    }

    if let Some(parent) = args.output.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let write_header = !args.append || !args.output.exists();
    let mut start_id: u64 = 0;
    if args.append && args.output.exists() {
        if let Ok(content) = std::fs::read_to_string(&args.output) {
            start_id = content.lines().count().saturating_sub(1) as u64;
        }
    }

    let file = if args.append {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&args.output)?
    } else {
        File::create(&args.output)?
    };
    let mut w = BufWriter::with_capacity(1 << 20, file);
    if write_header {
        writeln!(
            w,
            "place_id,name,category,locality,region,lat,lon,importance"
        )?;
    }
    for (idx, p) in final_places.iter().enumerate() {
        writeln!(
            w,
            "{},{},{},{},{},{:.5},{:.5},{}",
            start_id + idx as u64,
            csv_escape(&p.name),
            p.category,
            csv_escape(&p.locality),
            args.region,
            p.lat,
            p.lon,
            p.importance,
        )?;
    }
    w.flush()?;

    eprintln!(
        "Extracted {} places for region {} -> {}",
        final_places.len(),
        args.region,
        args.output.display()
    );
    Ok(())
}
