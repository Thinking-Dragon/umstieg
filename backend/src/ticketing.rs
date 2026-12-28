use chrono::{DateTime, Duration as ChronoDuration, FixedOffset, NaiveTime, TimeZone};

use crate::model::{Itinerary, PaymentLink, TicketingInfo, TripLeg};

const MONTREAL_ISLAND_POLY: &[(f64, f64)] = &[
    (45.4050, -73.9750),
    (45.4550, -73.9500),
    (45.4950, -73.8800),
    (45.5150, -73.8200),
    (45.5250, -73.7600),
    (45.5450, -73.7050),
    (45.5600, -73.6620),
    (45.5880, -73.6350),
    (45.6220, -73.6000),
    (45.6600, -73.5450),
    (45.7060, -73.4750),
    (45.6750, -73.4700),
    (45.6200, -73.4950),
    (45.5650, -73.5150),
    (45.5150, -73.5320),
    (45.4850, -73.5320),
    (45.4580, -73.5340),
    (45.4300, -73.5620),
    (45.4150, -73.6050),
    (45.4240, -73.6650),
    (45.4280, -73.7350),
    (45.4180, -73.8200),
    (45.4000, -73.9250),
];

const LAVAL_POLY: &[(f64, f64)] = &[
    (45.5150, -73.8900),
    (45.5550, -73.8900),
    (45.6100, -73.8350),
    (45.6700, -73.7200),
    (45.7020, -73.5800),
    (45.6650, -73.5450),
    (45.6220, -73.6000),
    (45.5880, -73.6350),
    (45.5600, -73.6620),
    (45.5450, -73.7050),
    (45.5250, -73.7600),
    (45.5150, -73.8200),
];

const LONGUEUIL_AGGLO_POLY: &[(f64, f64)] = &[
    (45.4120, -73.4750),
    (45.4680, -73.5250),
    (45.5150, -73.5320),
    (45.5650, -73.5150),
    (45.6250, -73.4750),
    (45.6200, -73.4000),
    (45.5550, -73.3700),
    (45.4950, -73.3700),
    (45.4300, -73.4050),
    (45.4050, -73.4450),
];

const ARTM_ZONE_C_POLY: &[(f64, f64)] = &[
    (45.3200, -74.1600),
    (45.4800, -74.1800),
    (45.6300, -74.0800),
    (45.7600, -73.9200),
    (45.8000, -73.6600),
    (45.7900, -73.3600),
    (45.6800, -73.2400),
    (45.5200, -73.2100),
    (45.3700, -73.2600),
    (45.2900, -73.4700),
    (45.2900, -73.8400),
];

fn point_in_polygon(lat: f64, lon: f64, poly: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let (yi, xi) = poly[i];
        let (yj, xj) = poly[j];
        let intersect = ((yi > lat) != (yj > lat))
            && (lon < (xj - xi) * (lat - yi) / (yj - yi + 1e-12) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn artm_zone_for_point(lat: f64, lon: f64, stop_name: &str, operator: Option<&str>) -> u8 {
    let name_l = stop_name.to_lowercase();
    if name_l.contains("montmorency")
        || name_l.contains("de la concorde")
        || name_l.contains("station cartier")
        || name_l.contains("longueuil")
        || name_l.contains("brossard")
        || name_l.contains("du quartier")
        || name_l.contains("panama")
        || name_l.contains("boucherville")
        || name_l.contains("saint-lambert")
        || name_l.contains("saint-bruno") && name_l.contains("promenades")
    {
        return 1;
    }
    if name_l.contains("saint-jérôme")
        || name_l.contains("saint-jerome")
        || name_l.contains("saint-jean-sur-richelieu")
        || name_l.contains("saint-hyacinthe")
        || name_l.contains("sorel")
        || name_l.contains("joliette")
        || name_l.contains("valleyfield")
    {
        return 3;
    }
    if point_in_polygon(lat, lon, MONTREAL_ISLAND_POLY) {
        return 0;
    }
    if point_in_polygon(lat, lon, LAVAL_POLY) || point_in_polygon(lat, lon, LONGUEUIL_AGGLO_POLY) {
        return 1;
    }
    if let Some(op) = operator {
        let op_l = op.to_lowercase();
        if op_l.contains("laval") || op_l.contains("longueuil") {
            return 1;
        }
        if op_l.contains("saint-jean") {
            return 3;
        }
    }
    if point_in_polygon(lat, lon, ARTM_ZONE_C_POLY) {
        return 2;
    }
    3
}

fn format_travel_date(iso: &str) -> String {
    if let Ok(dt) = DateTime::<FixedOffset>::parse_from_rfc3339(iso) {
        dt.format("%a, %b %-d, %Y").to_string()
    } else {
        iso.chars().take(10).collect()
    }
}

fn add_minutes_iso(iso: &str, minutes: i64) -> String {
    if let Ok(dt) = DateTime::<FixedOffset>::parse_from_rfc3339(iso) {
        (dt + ChronoDuration::minutes(minutes)).to_rfc3339()
    } else {
        iso.to_string()
    }
}

fn next_day_5am_iso(iso: &str) -> String {
    if let Ok(dt) = DateTime::<FixedOffset>::parse_from_rfc3339(iso) {
        let next_date = dt.date_naive() + ChronoDuration::days(1);
        let naive = next_date.and_time(NaiveTime::from_hms_opt(5, 0, 0).unwrap());
        if let Some(local) = dt.offset().from_local_datetime(&naive).single() {
            return local.to_rfc3339();
        }
    }
    add_minutes_iso(iso, 24 * 60)
}

fn build_montreal_ticketing(itinerary: &Itinerary) -> TicketingInfo {
    let transit_legs: Vec<&TripLeg> = itinerary
        .legs
        .iter()
        .filter(|l| l.mode != "walk" && l.mode != "shared_bike")
        .collect();
    let has_bike = itinerary.legs.iter().any(|l| l.mode == "shared_bike");
    let first_transit_iso = transit_legs
        .first()
        .map(|l| l.from.time_iso.as_str())
        .unwrap_or(itinerary.departure_time_iso.as_str());
    let travel_date = format_travel_date(first_transit_iso);

    if transit_legs.is_empty() {
        let mut payment_steps = Vec::new();
        let mut links = Vec::new();
        let (product_name, fare) = if has_bike {
            payment_steps.push(
                "Unlock a BIXI bike using the BIXI app or a credit card at the dock kiosk."
                    .to_string(),
            );
            links.push(PaymentLink {
                label: "BIXI Pricing".to_string(),
                url: "https://bixi.com/en/pricing".to_string(),
                kind: "bike".to_string(),
            });
            ("BIXI One-Way Ride".to_string(), 3.50)
        } else {
            payment_steps.push("No transit ticket required for a walking-only trip.".to_string());
            ("No ticket required".to_string(), 0.0)
        };
        return TicketingInfo {
            authority: if has_bike {
                "BIXI Montréal".to_string()
            } else {
                "Pedestrian".to_string()
            },
            product_name,
            currency: "CAD".to_string(),
            regular_fare: fare,
            reduced_fare: None,
            reduced_label: None,
            zones: Vec::new(),
            zones_summary: "No fare zone".to_string(),
            travel_date,
            valid_from_iso: itinerary.departure_time_iso.clone(),
            valid_until_iso: itinerary.arrival_time_iso.clone(),
            validity_label: if has_bike {
                "Pay-per-ride".to_string()
            } else {
                "Free".to_string()
            },
            is_estimate: has_bike,
            payment_steps,
            links,
        };
    }

    let mut zone_mask = 0u8;
    let mut uses_rapid_or_rail = false;
    let mut uses_747 = false;
    let mut uses_bus = false;
    let mut uses_via = false;

    for leg in &transit_legs {
        if leg
            .operator
            .as_deref()
            .map(|o| o.to_lowercase().contains("via rail"))
            .unwrap_or(false)
        {
            uses_via = true;
        }
        if leg.mode == "bus" {
            uses_bus = true;
            if leg.line_short_name.as_deref() == Some("747") {
                uses_747 = true;
            }
        } else {
            uses_rapid_or_rail = true;
        }
        let op = leg.operator.as_deref();
        let z_from = artm_zone_for_point(leg.from.lat, leg.from.lon, &leg.from.name, op);
        let z_to = artm_zone_for_point(leg.to.lat, leg.to.lon, &leg.to.name, op);
        zone_mask |= 1 << z_from;
        zone_mask |= 1 << z_to;
        for stop in &leg.intermediate_stops {
            let zs = artm_zone_for_point(stop.lat, stop.lon, &stop.name, op);
            zone_mask |= 1 << zs;
        }
    }

    let zone_names = ["Zone A", "Zone B", "Zone C", "Zone D"];
    let mut zones: Vec<String> = Vec::new();
    let mut max_zone = 0u8;
    for z in 0..4u8 {
        if (zone_mask & (1 << z)) != 0 {
            zones.push(zone_names[z as usize].to_string());
            max_zone = z;
        }
    }
    if zones.is_empty() {
        zones.push("Zone A".to_string());
    }
    let zones_summary = if zones.len() == 1 {
        zones[0].clone()
    } else {
        let letters: Vec<&str> = zones
            .iter()
            .filter_map(|z| z.strip_prefix("Zone "))
            .collect();
        format!("Zones {}", letters.join(" + "))
    };

    let has_a = (zone_mask & 1) != 0;
    let has_d = (zone_mask & 8) != 0;

    let (product_name, regular_fare, reduced_fare, validity_mins, validity_label) = if uses_747 && max_zone == 0 {
        (
            "24 hrs, All Modes A (747 YUL)".to_string(),
            11.25,
            None,
            24 * 60,
            "Valid 24 hours (includes 747 YUL & Zone A)".to_string(),
        )
    } else if !uses_rapid_or_rail && !has_d && max_zone >= 1 {
        (
            "1-trip, Bus (Zones A–C)".to_string(),
            3.75,
            Some(2.75),
            120,
            "Valid 120 min (bus transfers across Zones A–C)".to_string(),
        )
    } else if !uses_rapid_or_rail && !has_a && has_d {
        (
            "1-trip, Out-of-Territory Bus".to_string(),
            3.75,
            Some(2.75),
            120,
            "Valid 120 min (Zones C–D bus)".to_string(),
        )
    } else if max_zone == 0 {
        (
            "1-trip, All Modes A".to_string(),
            3.75,
            Some(2.75),
            120,
            "Valid 120 min from first validation".to_string(),
        )
    } else if max_zone == 1 {
        (
            "1-trip, All Modes AB".to_string(),
            5.00,
            Some(3.50),
            120,
            "Valid 120 min from first validation".to_string(),
        )
    } else if max_zone == 2 {
        (
            "1-trip, All Modes ABC".to_string(),
            7.00,
            Some(4.75),
            120,
            "Valid 120 min from first validation".to_string(),
        )
    } else {
        (
            "1-trip, All Modes ABCD".to_string(),
            9.50,
            Some(6.75),
            120,
            "Valid 120 min from first validation".to_string(),
        )
    };

    let mut payment_steps = Vec::new();
    if uses_747 {
        payment_steps.push(
            "Buy a 24 hrs All Modes A ticket ($11.25) at YUL airport kiosks, Metro vending machines, or reload your OPUS card via the Chrono app (exact $11.25 coins also accepted on board)."
                .to_string(),
        );
    } else if uses_rapid_or_rail {
        payment_steps.push(
            "Load this fare onto an OPUS card (Chrono app NFC or vending machine) or buy an Occasional smart card at any Metro, REM, or exo station before boarding."
                .to_string(),
        );
        payment_steps.push(
            "Tap your card at fare gates (Metro/REM) or platform validators (exo rail) — cash is not accepted at Metro or REM gates."
                .to_string(),
        );
    } else if uses_bus {
        payment_steps.push(
            "Tap an OPUS card (reloadable in the Chrono app) or Occasional smart card when boarding, or pay exact change ($3.75) in coins on board."
                .to_string(),
        );
    }
    if uses_via {
        payment_steps.push(
            "VIA Rail intercity segments require a separate reservation purchased directly from VIA Rail."
                .to_string(),
        );
    }
    if has_bike {
        payment_steps.push(
            "BIXI bike-share leg is billed separately in the BIXI app or dock kiosk.".to_string(),
        );
    }

    let mut links = vec![
        PaymentLink {
            label: "Reload OPUS (Chrono)".to_string(),
            url: "https://www.artm.quebec/en/chrono/".to_string(),
            kind: "app".to_string(),
        },
        PaymentLink {
            label: "ARTM Fare Schedule".to_string(),
            url: "https://www.artm.quebec/en/fare-schedule/".to_string(),
            kind: "tariff".to_string(),
        },
        PaymentLink {
            label: "Points of Sale".to_string(),
            url: "https://www.artm.quebec/en/points-of-sale/".to_string(),
            kind: "map".to_string(),
        },
    ];
    if has_bike {
        links.push(PaymentLink {
            label: "BIXI Pricing".to_string(),
            url: "https://bixi.com/en/pricing".to_string(),
            kind: "bike".to_string(),
        });
    }

    TicketingInfo {
        authority: "ARTM".to_string(),
        product_name,
        currency: "CAD".to_string(),
        regular_fare,
        reduced_fare,
        reduced_label: reduced_fare.map(|_| "Reduced (6–17 / 65+)".to_string()),
        zones,
        zones_summary,
        travel_date,
        valid_from_iso: first_transit_iso.to_string(),
        valid_until_iso: add_minutes_iso(first_transit_iso, validity_mins),
        validity_label,
        is_estimate: uses_via,
        payment_steps,
        links,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SwissUnion {
    Zvv,
    Unireso,
    Libero,
    Tnw,
    Mobilis,
    Passepartout,
    Arcobaleno,
    Ostwind,
    National,
}

fn swiss_union_and_zone(lat: f64, lon: f64, stop_name: &str) -> (SwissUnion, &'static str) {
    let nl = stop_name.to_lowercase();
    if (47.16..=47.69).contains(&lat) && (8.35..=8.98).contains(&lon) {
        if nl.contains("flughafen") || nl.starts_with("kloten") || nl.starts_with("opfikon") || nl.starts_with("wallisellen") {
            return (SwissUnion::Zvv, "121");
        }
        if nl.starts_with("winterthur") {
            return (SwissUnion::Zvv, "120");
        }
        let d_zh = ((lat - 47.3779) * 111.0).hypot((lon - 8.5402) * 75.0);
        if d_zh <= 6.2 || nl.starts_with("zürich") || nl.starts_with("zurich") {
            return (SwissUnion::Zvv, "110");
        }
        if lat > 47.46 && lon < 8.65 {
            return (SwissUnion::Zvv, "113");
        }
        if lat < 47.32 && lon < 8.62 {
            return (SwissUnion::Zvv, "150");
        }
        if lon > 8.66 && lat < 47.42 {
            return (SwissUnion::Zvv, "131");
        }
        if lon < 8.46 {
            return (SwissUnion::Zvv, "154");
        }
        return (SwissUnion::Zvv, "111");
    }
    if (46.12..=46.37).contains(&lat) && (5.95..=6.31).contains(&lon) {
        return (SwissUnion::Unireso, "10");
    }
    if (46.70..=47.28).contains(&lat) && (7.12..=7.85).contains(&lon) {
        let d_be = ((lat - 46.9488) * 111.0).hypot((lon - 7.4391) * 76.0);
        if d_be <= 5.5 || nl.starts_with("bern") {
            return (SwissUnion::Libero, "100");
        }
        if d_be <= 11.0 {
            return (SwissUnion::Libero, "101");
        }
        if lat > 47.08 && lon < 7.36 {
            return (SwissUnion::Libero, "300");
        }
        if lat < 46.82 {
            return (SwissUnion::Libero, "700");
        }
        return (SwissUnion::Libero, "200");
    }
    if (47.40..=47.61).contains(&lat) && (7.45..=7.92).contains(&lon) {
        let d_bs = ((lat - 47.5474) * 111.0).hypot((lon - 7.5896) * 75.0);
        if d_bs <= 6.5 || nl.starts_with("basel") {
            return (SwissUnion::Tnw, "10");
        }
        return (SwissUnion::Tnw, "11");
    }
    if (46.38..=46.85).contains(&lat) && (6.18..=7.05).contains(&lon) {
        let d_ls = ((lat - 46.5168) * 111.0).hypot((lon - 6.6291) * 76.0);
        if d_ls <= 6.0 || nl.starts_with("lausanne") {
            return (SwissUnion::Mobilis, "11");
        }
        if lon > 6.78 {
            return (SwissUnion::Mobilis, "70");
        }
        if lon < 6.38 {
            return (SwissUnion::Mobilis, "20");
        }
        return (SwissUnion::Mobilis, "12");
    }
    if (46.82..=47.25).contains(&lat) && (7.95..=8.52).contains(&lon) {
        let d_lu = ((lat - 47.0502) * 111.0).hypot((lon - 8.3102) * 76.0);
        if d_lu <= 6.5 || nl.starts_with("luzern") {
            return (SwissUnion::Passepartout, "10");
        }
        return (SwissUnion::Passepartout, "20");
    }
    if (45.82..=46.55).contains(&lat) && (8.60..=9.15).contains(&lon) {
        if lat < 46.10 {
            return (SwissUnion::Arcobaleno, "10");
        }
        if lon < 8.90 {
            return (SwissUnion::Arcobaleno, "30");
        }
        return (SwissUnion::Arcobaleno, "20");
    }
    if (47.10..=47.75).contains(&lat) && (8.95..=9.65).contains(&lon) {
        let d_sg = ((lat - 47.4232) * 111.0).hypot((lon - 9.3698) * 75.0);
        if d_sg <= 6.5 || nl.starts_with("st. gallen") {
            return (SwissUnion::Ostwind, "210");
        }
        return (SwissUnion::Ostwind, "211");
    }
    (SwissUnion::National, "CH")
}

fn union_meta(u: SwissUnion) -> (&'static str, &'static str, &'static str) {
    match u {
        SwissUnion::Zvv => (
            "ZVV",
            "ZVV Tickets",
            "https://www.zvv.ch/en/travelcards-and-tickets/tickets.html",
        ),
        SwissUnion::Unireso => ("Unireso", "tpg Fares", "https://www.tpg.ch/en/fares"),
        SwissUnion::Libero => ("Libero", "Libero Tickets", "https://www.mylibero.ch/en"),
        SwissUnion::Tnw => ("TNW", "TNW Tickets", "https://www.tnw.ch/en"),
        SwissUnion::Mobilis => ("Mobilis", "Mobilis Fares", "https://www.mobilis-vaud.ch/"),
        SwissUnion::Passepartout => (
            "Passepartout",
            "Passepartout",
            "https://www.passepartout.ch/",
        ),
        SwissUnion::Arcobaleno => (
            "Arcobaleno",
            "Arcobaleno",
            "https://www.arcobaleno.ch/",
        ),
        SwissUnion::Ostwind => ("Ostwind", "Ostwind", "https://www.ostwind.ch/"),
        SwissUnion::National => (
            "SBB / Direct Traffic",
            "SBB Tickets",
            "https://www.sbb.ch/en/tickets-offers/tickets.html",
        ),
    }
}

fn build_swiss_ticketing(itinerary: &Itinerary) -> TicketingInfo {
    let transit_legs: Vec<&TripLeg> = itinerary
        .legs
        .iter()
        .filter(|l| l.mode != "walk" && l.mode != "shared_bike")
        .collect();
    let has_bike = itinerary.legs.iter().any(|l| l.mode == "shared_bike");
    let first_transit_iso = transit_legs
        .first()
        .map(|l| l.from.time_iso.as_str())
        .unwrap_or(itinerary.departure_time_iso.as_str());
    let travel_date = format_travel_date(first_transit_iso);

    if transit_legs.is_empty() {
        let mut payment_steps = Vec::new();
        let mut links = Vec::new();
        let (product_name, fare) = if has_bike {
            payment_steps.push(
                "Unlock a PubliBike using the PubliBike app or your SwissPass card.".to_string(),
            );
            links.push(PaymentLink {
                label: "PubliBike Pricing".to_string(),
                url: "https://www.publibike.ch/en/publibike/pricing".to_string(),
                kind: "bike".to_string(),
            });
            ("PubliBike Ride".to_string(), 3.50)
        } else {
            payment_steps.push("No transit ticket required for a walking-only trip.".to_string());
            ("No ticket required".to_string(), 0.0)
        };
        return TicketingInfo {
            authority: if has_bike {
                "PubliBike".to_string()
            } else {
                "Pedestrian".to_string()
            },
            product_name,
            currency: "CHF".to_string(),
            regular_fare: fare,
            reduced_fare: None,
            reduced_label: None,
            zones: Vec::new(),
            zones_summary: "No fare zone".to_string(),
            travel_date,
            valid_from_iso: itinerary.departure_time_iso.clone(),
            valid_until_iso: itinerary.arrival_time_iso.clone(),
            validity_label: if has_bike {
                "Pay-per-ride".to_string()
            } else {
                "Free".to_string()
            },
            is_estimate: has_bike,
            payment_steps,
            links,
        };
    }

    let mut unions: Vec<SwissUnion> = Vec::new();
    let mut raw_zones: Vec<&'static str> = Vec::new();
    let mut transit_km = 0.0f64;

    for leg in &transit_legs {
        transit_km += (leg.distance_m as f64) / 1000.0;
        let pts = std::iter::once((leg.from.lat, leg.from.lon, leg.from.name.as_str()))
            .chain(
                leg.intermediate_stops
                    .iter()
                    .map(|s| (s.lat, s.lon, s.name.as_str())),
            )
            .chain(std::iter::once((
                leg.to.lat,
                leg.to.lon,
                leg.to.name.as_str(),
            )));
        for (lat, lon, name) in pts {
            let (u, z) = swiss_union_and_zone(lat, lon, name);
            if !unions.contains(&u) {
                unions.push(u);
            }
            if !raw_zones.contains(&z) {
                raw_zones.push(z);
            }
        }
    }

    let single_union = if unions.len() == 1 && unions[0] != SwissUnion::National {
        Some(unions[0])
    } else {
        None
    };

    let (
        authority,
        product_name,
        regular_fare,
        reduced_fare,
        zones,
        zones_summary,
        valid_until_iso,
        validity_label,
        is_estimate,
    ) = if let Some(u) = single_union {
        let (u_name, _, _) = union_meta(u);
        let z_count = raw_zones.len();
        let (reg, red, mins, prod) = match u {
            SwissUnion::Zvv => {
                let effective = z_count
                    + usize::from(raw_zones.contains(&"110"))
                    + usize::from(raw_zones.contains(&"120"));
                match effective {
                    0..=2 => (4.80, 3.40, 60, "Single Ticket (1–2 zones, 2nd cl.)"),
                    3 => (7.40, 3.70, 60, "Single Ticket (3 zones, 2nd cl.)"),
                    4 => (9.60, 4.80, 120, "Single Ticket (4 zones, 2nd cl.)"),
                    _ => (11.60, 5.80, 120, "Single Ticket (5+ zones, 2nd cl.)"),
                }
            }
            SwissUnion::Unireso => (3.00, 2.00, 60, "Tout Genève (Zone 10)"),
            SwissUnion::Libero => match z_count {
                0..=2 => (4.80, 3.00, 60, "Single Ticket (2 zones, 2nd cl.)"),
                3 => (7.00, 3.50, 60, "Single Ticket (3 zones, 2nd cl.)"),
                _ => (9.40, 4.70, 120, "Single Ticket (4+ zones, 2nd cl.)"),
            },
            SwissUnion::Tnw => match z_count {
                0..=1 => (4.00, 2.80, 60, "Single Ticket (1 zone, 2nd cl.)"),
                2 => (5.20, 3.20, 60, "Single Ticket (2 zones, 2nd cl.)"),
                _ => (7.20, 3.60, 120, "Single Ticket (3+ zones, 2nd cl.)"),
            },
            SwissUnion::Mobilis => match z_count {
                0..=2 => (4.00, 2.80, 60, "Single Ticket (2 zones, 2nd cl.)"),
                3 => (6.00, 3.00, 60, "Single Ticket (3 zones, 2nd cl.)"),
                _ => (8.40, 4.20, 120, "Single Ticket (4+ zones, 2nd cl.)"),
            },
            SwissUnion::Passepartout => match z_count {
                0..=1 => (4.50, 3.20, 60, "Single Ticket (1 zone, 2nd cl.)"),
                _ => (6.80, 3.40, 60, "Single Ticket (2+ zones, 2nd cl.)"),
            },
            SwissUnion::Arcobaleno => match z_count {
                0..=1 => (3.80, 2.60, 60, "Single Ticket (1 zone, 2nd cl.)"),
                _ => (5.80, 2.90, 60, "Single Ticket (2+ zones, 2nd cl.)"),
            },
            SwissUnion::Ostwind => match z_count {
                0..=1 => (4.00, 2.80, 60, "Single Ticket (1 zone, 2nd cl.)"),
                _ => (6.40, 3.20, 60, "Single Ticket (2+ zones, 2nd cl.)"),
            },
            SwissUnion::National => (0.0, 0.0, 60, ""),
        };
        let zone_tags: Vec<String> = raw_zones
            .iter()
            .map(|z| format!("{u_name} {z}"))
            .collect();
        let summary = if zone_tags.len() == 1 {
            format!("{u_name} Zone {}", raw_zones[0])
        } else {
            format!("{u_name} Zones {}", raw_zones.join(" + "))
        };
        (
            u_name.to_string(),
            prod.to_string(),
            reg,
            Some(red),
            zone_tags,
            summary,
            add_minutes_iso(first_transit_iso, mins),
            format!("Valid {mins} min across listed zones"),
            false,
        )
    } else {
        let reg = ((3.4 + transit_km * 0.34).min(118.0) * 5.0).round() / 5.0;
        let red = ((reg * 0.5) * 5.0).round() / 5.0;
        let mut union_tags: Vec<String> = unions
            .iter()
            .filter(|&&u| u != SwissUnion::National)
            .map(|&u| union_meta(u).0.to_string())
            .collect();
        if union_tags.is_empty() {
            union_tags.push("National CH".to_string());
        } else {
            union_tags.insert(0, "Direct Traffic".to_string());
        }
        (
            "SBB / Direct Traffic".to_string(),
            "Point-to-Point Ticket (2nd cl.)".to_string(),
            reg,
            Some(red),
            union_tags,
            "National Direct Traffic (inter-regional)".to_string(),
            next_day_5am_iso(first_transit_iso),
            "Valid all travel day until 05:00 next morning".to_string(),
            true,
        )
    };

    let mut payment_steps = vec![
        "Buy before boarding in SBB Mobile (or swipe EasyRide for automatic best fare), FAIRTIQ, or at any station ticket machine (card, TWINT, Apple/Google Pay)."
            .to_string(),
        "Covered by GA Travelcard & Swiss Travel Pass; Half-Fare (Halbtax) holders pay the reduced price."
            .to_string(),
    ];
    if single_union.is_none() {
        payment_steps.push(
            "Tip: Book a Supersaver Ticket on SBB.ch or SBB Mobile in advance for up to 70% off a fixed departure."
                .to_string(),
        );
    }
    if has_bike {
        payment_steps.push(
            "PubliBike leg is billed separately in the PubliBike app or via SwissPass.".to_string(),
        );
    }

    let mut links = vec![
        PaymentLink {
            label: "Buy on SBB.ch".to_string(),
            url: "https://www.sbb.ch/en/tickets-offers/tickets.html".to_string(),
            kind: "app".to_string(),
        },
        PaymentLink {
            label: "FAIRTIQ App".to_string(),
            url: "https://fairtiq.com/en/".to_string(),
            kind: "app".to_string(),
        },
    ];
    if let Some(u) = single_union {
        let (_, label, url) = union_meta(u);
        links.push(PaymentLink {
            label: label.to_string(),
            url: url.to_string(),
            kind: "tariff".to_string(),
        });
    }
    if has_bike {
        links.push(PaymentLink {
            label: "PubliBike".to_string(),
            url: "https://www.publibike.ch/en/publibike/pricing".to_string(),
            kind: "bike".to_string(),
        });
    }

    TicketingInfo {
        authority,
        product_name,
        currency: "CHF".to_string(),
        regular_fare,
        reduced_fare,
        reduced_label: reduced_fare.map(|_| "Half-Fare (Halbtax)".to_string()),
        zones,
        zones_summary,
        travel_date,
        valid_from_iso: first_transit_iso.to_string(),
        valid_until_iso,
        validity_label,
        is_estimate,
        payment_steps,
        links,
    }
}

pub fn attach_ticketing(itinerary: &mut Itinerary) {
    let lon = itinerary
        .legs
        .first()
        .map(|l| l.from.lon)
        .unwrap_or(8.5);
    let info = if lon < -20.0 {
        build_montreal_ticketing(itinerary)
    } else {
        build_swiss_ticketing(itinerary)
    };
    itinerary.fare_estimate_chf = info.regular_fare;
    itinerary.ticketing = Some(info);
}
