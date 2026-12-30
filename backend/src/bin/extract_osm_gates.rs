use std::fs::OpenOptions;
use std::io::{BufWriter, Write};
use std::path::PathBuf;

use clap::Parser;
use osmpbf::{Element, ElementReader};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Deserialize;

#[derive(Parser, Debug)]
#[command(name = "extract_osm_gates")]
struct Args {
    #[arg(long)]
    airports: PathBuf,

    #[arg(long)]
    input: Vec<PathBuf>,

    #[arg(long)]
    output: PathBuf,
}

#[derive(Debug, Deserialize)]
struct AirportsFile {
    airports: Vec<AirportSeed>,
}

#[derive(Debug, Deserialize)]
struct AirportSeed {
    iata: String,
    lat: f64,
    lon: f64,
}

fn haversine_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    const R: f64 = 6_371_000.0;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat * 0.5).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon * 0.5).sin().powi(2);
    2.0 * R * a.sqrt().asin()
}

fn nearest_airport<'a>(airports: &'a [AirportSeed], lat: f64, lon: f64) -> Option<&'a AirportSeed> {
    let mut best: Option<(&AirportSeed, f64)> = None;
    for ap in airports {
        if (ap.lat - lat).abs() > 0.05 || (ap.lon - lon).abs() > 0.07 {
            continue;
        }
        let d = haversine_m(ap.lat, ap.lon, lat, lon);
        if d <= 4_500.0 && best.map(|b| d < b.1).unwrap_or(true) {
            best = Some((ap, d));
        }
    }
    best.map(|b| b.0)
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let raw = std::fs::read_to_string(&args.airports)?;
    let parsed: AirportsFile = serde_json::from_str(&raw)?;
    let airports = parsed.airports;

    let mut seen: FxHashSet<(String, String)> = FxHashSet::default();
    let mut rows: Vec<(String, String, String, f64, f64)> = Vec::new();
    let mut counts: FxHashMap<String, usize> = FxHashMap::default();

    for pbf in &args.input {
        if !pbf.exists() {
            continue;
        }
        let reader = ElementReader::from_path(pbf)?;
        reader.for_each(|element| {
            let (lat, lon, tags): (f64, f64, Vec<(&str, &str)>) = match element {
                Element::Node(n) => (n.lat(), n.lon(), n.tags().collect()),
                Element::DenseNode(n) => (n.lat(), n.lon(), n.tags().collect()),
                _ => return,
            };
            let mut is_gate = false;
            let mut gate_ref: Option<&str> = None;
            let mut name: Option<&str> = None;
            let mut terminal: Option<&str> = None;
            for (k, v) in tags {
                match k {
                    "aeroway" if v == "gate" => is_gate = true,
                    "ref" => gate_ref = Some(v),
                    "name" => name = Some(v),
                    "terminal" | "addr:unit" | "level" => {
                        if terminal.is_none() && k == "terminal" {
                            terminal = Some(v);
                        }
                    }
                    _ => {}
                }
            }
            if !is_gate {
                return;
            }
            let raw_ref = gate_ref
                .or(name)
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 24);
            let Some(g_ref) = raw_ref else {
                return;
            };
            let Some(ap) = nearest_airport(&airports, lat, lon) else {
                return;
            };
            let norm_ref = g_ref
                .trim_start_matches("Gate ")
                .trim_start_matches("gate ")
                .trim_start_matches("Porte ")
                .trim()
                .to_uppercase();
            if norm_ref.is_empty() {
                return;
            }
            let key = (ap.iata.clone(), norm_ref.clone());
            if seen.insert(key) {
                let term = terminal.unwrap_or("").trim().to_string();
                *counts.entry(ap.iata.clone()).or_insert(0) += 1;
                rows.push((ap.iata.clone(), norm_ref, term, lat, lon));
            }
        })?;
    }

    rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    if let Some(parent) = args.output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&args.output)?;
    let mut w = BufWriter::new(file);
    writeln!(w, "iata,gate_ref,terminal,lat,lon")?;
    for (iata, gate_ref, terminal, lat, lon) in &rows {
        writeln!(
            w,
            "{},{},{},{:.6},{:.6}",
            csv_escape(iata),
            csv_escape(gate_ref),
            csv_escape(terminal),
            lat,
            lon
        )?;
    }
    w.flush()?;

    let mut summary: Vec<_> = counts.into_iter().collect();
    summary.sort_by(|a, b| a.0.cmp(&b.0));
    println!("Extracted {} OSM airport gates into {}", rows.len(), args.output.display());
    for (iata, cnt) in summary {
        println!("  {iata}: {cnt} gates");
    }
    Ok(())
}
