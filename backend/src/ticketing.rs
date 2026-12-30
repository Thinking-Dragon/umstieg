use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration as ChronoDuration, FixedOffset, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};

use crate::model::{Itinerary, PaymentLink, TicketingInfo, TripLeg, haversine_m};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValiditySpec {
    pub kind: String,
    #[serde(default)]
    pub value: i64,
    #[serde(default)]
    pub hour: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneBadge {
    pub id: String,
    pub label: String,
    #[serde(default = "default_tone")]
    pub tone: String,
}

fn default_tone() -> String {
    "neutral".to_string()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BikeShareTariff {
    pub authority: String,
    pub product_name: String,
    pub regular_fare: f64,
    pub validity_minutes: i64,
    pub validity_label: String,
    pub step: String,
    pub composite_step: String,
    pub link: PaymentLink,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneRule {
    pub id: String,
    pub label: String,
    pub group: String,
    #[serde(default = "default_tone")]
    pub tone: String,
    #[serde(default)]
    pub order: u32,
    #[serde(default)]
    pub bbox: Option<[f64; 4]>,
    #[serde(default)]
    pub polygon: Option<Vec<[f64; 2]>>,
    #[serde(default)]
    pub center_radius_km: Option<[f64; 3]>,
    #[serde(default)]
    pub name_keywords: Vec<String>,
    #[serde(default)]
    pub operator_keywords: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpecialFareRule {
    #[serde(default)]
    pub match_line_names: Vec<String>,
    pub product_name: String,
    pub regular_fare: f64,
    #[serde(default)]
    pub reduced_fare: Option<f64>,
    pub validity: ValiditySpec,
    pub validity_label: String,
    #[serde(default)]
    pub zones: Vec<ZoneBadge>,
    pub zones_summary: String,
    #[serde(default)]
    pub payment_steps: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BusOnlyProduct {
    pub product_name: String,
    pub regular_fare: f64,
    #[serde(default)]
    pub reduced_fare: Option<f64>,
    pub validity: ValiditySpec,
    pub validity_label: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneCombinationRule {
    pub max_order: u32,
    pub product_name: String,
    pub regular_fare: f64,
    #[serde(default)]
    pub reduced_fare: Option<f64>,
    pub validity: ValiditySpec,
    pub validity_label: String,
    #[serde(default)]
    pub zones: Vec<ZoneBadge>,
    pub zones_summary: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneCountTier {
    pub max_zones: usize,
    pub product_name: String,
    pub regular_fare: f64,
    #[serde(default)]
    pub reduced_fare: Option<f64>,
    pub validity_minutes: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupFareTable {
    pub authority: String,
    #[serde(default)]
    pub link: Option<PaymentLink>,
    #[serde(default)]
    pub double_weight_zones: Vec<String>,
    #[serde(default)]
    pub bus_only_max_order: Option<u32>,
    #[serde(default)]
    pub bus_only_product: Option<BusOnlyProduct>,
    #[serde(default)]
    pub bus_only_outer_product: Option<BusOnlyProduct>,
    #[serde(default)]
    pub combinations: Vec<ZoneCombinationRule>,
    #[serde(default)]
    pub tiers_by_zone_count: Vec<ZoneCountTier>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DistanceFallback {
    pub authority: String,
    pub product_name: String,
    pub base_fare: f64,
    pub per_km: f64,
    pub min_fare: f64,
    pub max_fare: f64,
    pub round_step: f64,
    #[serde(default)]
    pub reduced_multiplier: Option<f64>,
    pub validity: ValiditySpec,
    pub validity_label: String,
    #[serde(default)]
    pub zones_prefix: Option<String>,
    pub zones_summary: String,
    #[serde(default)]
    pub extra_steps: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionalStepRule {
    #[serde(default)]
    pub when_modes_any: Vec<String>,
    #[serde(default)]
    pub when_modes_only: Vec<String>,
    #[serde(default)]
    pub when_operators_any: Vec<String>,
    #[serde(default)]
    pub mark_estimate: bool,
    #[serde(default)]
    pub steps: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TariffSystem {
    pub id: String,
    pub region_id: String,
    pub authority: String,
    pub currency: String,
    #[serde(default)]
    pub reduced_label: Option<String>,
    pub bbox: [f64; 4],
    #[serde(default)]
    pub bike_share: Option<BikeShareTariff>,
    #[serde(default)]
    pub default_zone: Option<ZoneRule>,
    #[serde(default)]
    pub zones: Vec<ZoneRule>,
    #[serde(default)]
    pub special_rules: Vec<SpecialFareRule>,
    #[serde(default)]
    pub group_tables: HashMap<String, GroupFareTable>,
    #[serde(default)]
    pub distance_fallback: Option<DistanceFallback>,
    #[serde(default)]
    pub default_steps: Vec<String>,
    #[serde(default)]
    pub conditional_steps: Vec<ConditionalStepRule>,
    #[serde(default)]
    pub links: Vec<PaymentLink>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TariffRegistry {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub systems: Vec<TariffSystem>,
}

#[derive(Debug, Clone, Serialize)]
struct MatchedZone {
    id: String,
    label: String,
    group: String,
    tone: String,
    order: u32,
}

fn bbox_contains(bbox: [f64; 4], lat: f64, lon: f64) -> bool {
    let [min_lat, max_lat, min_lon, max_lon] = bbox;
    if lat < min_lat || lat > max_lat {
        return false;
    }
    if min_lon <= max_lon {
        lon >= min_lon && lon <= max_lon
    } else {
        lon >= min_lon || lon <= max_lon
    }
}

fn point_in_polygon(lat: f64, lon: f64, poly: &[[f64; 2]]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let yi = poly[i][0];
        let xi = poly[i][1];
        let yj = poly[j][0];
        let xj = poly[j][1];
        let intersect = ((yi > lat) != (yj > lat))
            && (lon < (xj - xi) * (lat - yi) / (yj - yi + 1e-12) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn zone_rule_matches(
    rule: &ZoneRule,
    lat: f64,
    lon: f64,
    name_l: &str,
    op_l: Option<&str>,
) -> bool {
    if let Some(bbox) = rule.bbox {
        if !bbox_contains(bbox, lat, lon) {
            return false;
        }
    }

    let has_poly = rule.polygon.as_ref().is_some_and(|p| !p.is_empty());
    let has_rad = rule.center_radius_km.is_some();
    let has_name = !rule.name_keywords.is_empty();
    let has_op = !rule.operator_keywords.is_empty();

    if !has_poly && !has_rad && !has_name && !has_op {
        return rule.bbox.is_some();
    }

    if let Some(poly) = &rule.polygon {
        if !poly.is_empty() && point_in_polygon(lat, lon, poly) {
            return true;
        }
    }
    if let Some([clat, clon, rad_km]) = rule.center_radius_km {
        if haversine_m(lat, lon, clat, clon) <= rad_km * 1000.0 {
            return true;
        }
    }
    if has_name && rule.name_keywords.iter().any(|k| name_l.contains(k.as_str())) {
        return true;
    }
    if has_op {
        if let Some(op) = op_l {
            if rule.operator_keywords.iter().any(|k| op.contains(k.as_str())) {
                return true;
            }
        }
    }
    false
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

fn next_day_hour_iso(iso: &str, hour: u32) -> String {
    if let Ok(dt) = DateTime::<FixedOffset>::parse_from_rfc3339(iso) {
        let next_date = dt.date_naive() + ChronoDuration::days(1);
        let naive = next_date.and_time(NaiveTime::from_hms_opt(hour.min(23), 0, 0).unwrap());
        if let Some(local) = dt.offset().from_local_datetime(&naive).single() {
            return local.to_rfc3339();
        }
    }
    add_minutes_iso(iso, 24 * 60)
}

fn resolve_validity_until(start_iso: &str, spec: &ValiditySpec) -> String {
    match spec.kind.as_str() {
        "hours" => add_minutes_iso(start_iso, spec.value * 60),
        "until_next_day_hour" => next_day_hour_iso(start_iso, spec.hour),
        _ => add_minutes_iso(start_iso, spec.value.max(1)),
    }
}

impl TariffSystem {
    fn classify_point(&self, lat: f64, lon: f64, stop_name: &str, operator: Option<&str>) -> Option<MatchedZone> {
        let name_l = stop_name.to_lowercase();
        let op_l = operator.map(|s| s.to_lowercase());
        for rule in &self.zones {
            if zone_rule_matches(rule, lat, lon, &name_l, op_l.as_deref()) {
                return Some(MatchedZone {
                    id: rule.id.clone(),
                    label: rule.label.clone(),
                    group: rule.group.clone(),
                    tone: rule.tone.clone(),
                    order: rule.order,
                });
            }
        }
        self.default_zone.as_ref().map(|rule| MatchedZone {
            id: rule.id.clone(),
            label: rule.label.clone(),
            group: rule.group.clone(),
            tone: rule.tone.clone(),
            order: rule.order,
        })
    }

    fn build_ticketing(&self, itinerary: &Itinerary) -> TicketingInfo {
        let transit_legs: Vec<&TripLeg> = itinerary
            .legs
            .iter()
            .filter(|l| l.mode != "walk" && l.mode != "shared_bike")
            .collect();
        let has_bike = itinerary.legs.iter().any(|l| l.mode == "shared_bike");
        let first_iso = transit_legs
            .first()
            .map(|l| l.from.time_iso.as_str())
            .unwrap_or(itinerary.departure_time_iso.as_str());
        let travel_date = format_travel_date(first_iso);

        if transit_legs.is_empty() {
            if has_bike {
                if let Some(bike) = &self.bike_share {
                    return TicketingInfo {
                        authority: bike.authority.clone(),
                        product_name: bike.product_name.clone(),
                        currency: self.currency.clone(),
                        regular_fare: bike.regular_fare,
                        reduced_fare: None,
                        reduced_label: None,
                        zones: Vec::new(),
                        zone_tones: Vec::new(),
                        zones_summary: "Bike-share ride".to_string(),
                        travel_date,
                        valid_from_iso: first_iso.to_string(),
                        valid_until_iso: add_minutes_iso(first_iso, bike.validity_minutes),
                        validity_label: bike.validity_label.clone(),
                        is_estimate: true,
                        payment_steps: vec![bike.step.clone()],
                        links: vec![bike.link.clone()],
                    };
                }
            }
            return TicketingInfo {
                authority: "Pedestrian".to_string(),
                product_name: "No ticket required".to_string(),
                currency: self.currency.clone(),
                regular_fare: 0.0,
                reduced_fare: None,
                reduced_label: None,
                zones: Vec::new(),
                zone_tones: Vec::new(),
                zones_summary: "No fare zone".to_string(),
                travel_date,
                valid_from_iso: first_iso.to_string(),
                valid_until_iso: itinerary.arrival_time_iso.clone(),
                validity_label: "Free walking route".to_string(),
                is_estimate: false,
                payment_steps: vec!["No transit ticket required for a walking-only trip.".to_string()],
                links: Vec::new(),
            };
        }

        let mut links = self.links.clone();
        let mut payment_steps: Vec<String> = Vec::new();
        let mut is_estimate = false;

        for rule in &self.special_rules {
            let matched = !rule.match_line_names.is_empty()
                && transit_legs.iter().any(|l| {
                    l.line_short_name
                        .as_deref()
                        .map(|n| {
                            let t = n.trim();
                            rule.match_line_names.iter().any(|m| t.eq_ignore_ascii_case(m))
                        })
                        .unwrap_or(false)
                });
            if matched {
                payment_steps.extend(rule.payment_steps.clone());
                if has_bike {
                    if let Some(bike) = &self.bike_share {
                        payment_steps.push(bike.composite_step.clone());
                        links.push(bike.link.clone());
                    }
                }
                return TicketingInfo {
                    authority: self.authority.clone(),
                    product_name: rule.product_name.clone(),
                    currency: self.currency.clone(),
                    regular_fare: rule.regular_fare,
                    reduced_fare: rule.reduced_fare,
                    reduced_label: rule.reduced_fare.and_then(|_| self.reduced_label.clone()),
                    zones: rule.zones.iter().map(|z| z.label.clone()).collect(),
                    zone_tones: rule.zones.iter().map(|z| z.tone.clone()).collect(),
                    zones_summary: rule.zones_summary.clone(),
                    travel_date,
                    valid_from_iso: first_iso.to_string(),
                    valid_until_iso: resolve_validity_until(first_iso, &rule.validity),
                    validity_label: rule.validity_label.clone(),
                    is_estimate: false,
                    payment_steps,
                    links,
                };
            }
        }

        let mut matched_zones: Vec<MatchedZone> = Vec::new();
        let mut groups_seen: Vec<String> = Vec::new();
        let mut has_unclassified = false;

        for leg in &transit_legs {
            let op = leg.operator.as_deref();
            let points = std::iter::once(&leg.from)
                .chain(leg.intermediate_stops.iter())
                .chain(std::iter::once(&leg.to));
            for pt in points {
                if let Some(mz) = self.classify_point(pt.lat, pt.lon, &pt.name, op) {
                    if !groups_seen.contains(&mz.group) {
                        groups_seen.push(mz.group.clone());
                    }
                    if !matched_zones.iter().any(|z| z.id == mz.id) {
                        matched_zones.push(mz);
                    }
                } else {
                    has_unclassified = true;
                }
            }
        }
        matched_zones.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.label.cmp(&b.label)));

        let single_group = if !has_unclassified && groups_seen.len() == 1 {
            Some(groups_seen[0].clone())
        } else {
            None
        };

        let mut authority = self.authority.clone();
        let mut product_name = String::new();
        let mut regular_fare = 0.0;
        let mut reduced_fare: Option<f64> = None;
        let mut valid_until_iso = add_minutes_iso(first_iso, 60);
        let mut validity_label = String::new();
        let mut zones: Vec<String> = Vec::new();
        let mut zone_tones: Vec<String> = Vec::new();
        let mut zones_summary = String::new();
        let mut extra_steps: Vec<String> = Vec::new();

        let all_bus_only = transit_legs.iter().all(|l| l.mode == "bus");

        let mut handled_by_group = false;
        if let Some(group_key) = &single_group {
            if let Some(table) = self.group_tables.get(group_key) {
                authority = table.authority.clone();
                if let Some(glink) = &table.link {
                    if !links.iter().any(|l| l.url == glink.url) {
                        links.push(glink.clone());
                    }
                }

                if !table.combinations.is_empty() {
                    let min_order = matched_zones.iter().map(|z| z.order).min().unwrap_or(0);
                    let max_order = matched_zones.iter().map(|z| z.order).max().unwrap_or(0);
                    let bus_cap = table.bus_only_max_order.unwrap_or(u32::MAX);

                    if all_bus_only && max_order <= bus_cap {
                        if let Some(bp) = &table.bus_only_product {
                            product_name = bp.product_name.clone();
                            regular_fare = bp.regular_fare;
                            reduced_fare = bp.reduced_fare;
                            valid_until_iso = resolve_validity_until(first_iso, &bp.validity);
                            validity_label = bp.validity_label.clone();
                            zones = matched_zones.iter().map(|z| z.label.clone()).collect();
                            zone_tones = matched_zones.iter().map(|z| z.tone.clone()).collect();
                            zones_summary = if zones.len() == 1 {
                                zones[0].clone()
                            } else {
                                zones.join(" + ")
                            };
                            handled_by_group = true;
                        }
                    } else if all_bus_only && min_order > bus_cap {
                        if let Some(bp) = &table.bus_only_outer_product {
                            product_name = bp.product_name.clone();
                            regular_fare = bp.regular_fare;
                            reduced_fare = bp.reduced_fare;
                            valid_until_iso = resolve_validity_until(first_iso, &bp.validity);
                            validity_label = bp.validity_label.clone();
                            zones = matched_zones.iter().map(|z| z.label.clone()).collect();
                            zone_tones = matched_zones.iter().map(|z| z.tone.clone()).collect();
                            zones_summary = zones.join(" + ");
                            handled_by_group = true;
                        }
                    }

                    if !handled_by_group {
                        if let Some(combo) = table
                            .combinations
                            .iter()
                            .find(|c| max_order <= c.max_order)
                            .or_else(|| table.combinations.last())
                        {
                            product_name = combo.product_name.clone();
                            regular_fare = combo.regular_fare;
                            reduced_fare = combo.reduced_fare;
                            valid_until_iso = resolve_validity_until(first_iso, &combo.validity);
                            validity_label = combo.validity_label.clone();
                            zones = combo.zones.iter().map(|z| z.label.clone()).collect();
                            zone_tones = combo.zones.iter().map(|z| z.tone.clone()).collect();
                            zones_summary = combo.zones_summary.clone();
                            handled_by_group = true;
                        }
                    }
                } else if !table.tiers_by_zone_count.is_empty() {
                    let mut weighted_count = 0usize;
                    for z in &matched_zones {
                        let w = if table.double_weight_zones.iter().any(|dz| dz == &z.id) {
                            2
                        } else {
                            1
                        };
                        weighted_count += w;
                    }
                    let count = weighted_count.max(1);
                    if let Some(tier) = table
                        .tiers_by_zone_count
                        .iter()
                        .find(|t| count <= t.max_zones)
                        .or_else(|| table.tiers_by_zone_count.last())
                    {
                        product_name = tier.product_name.clone();
                        regular_fare = tier.regular_fare;
                        reduced_fare = tier.reduced_fare;
                        valid_until_iso = add_minutes_iso(first_iso, tier.validity_minutes);
                        validity_label = format!(
                            "Valid {} min across listed zones",
                            tier.validity_minutes
                        );
                        zones = matched_zones.iter().map(|z| z.label.clone()).collect();
                        zone_tones = matched_zones.iter().map(|z| z.tone.clone()).collect();
                        zones_summary = zones.join(" + ");
                        handled_by_group = true;
                    }
                }
            }
        }

        if !handled_by_group {
            if let Some(df) = &self.distance_fallback {
                let transit_km: f64 = transit_legs.iter().map(|l| l.distance_m as f64 / 1000.0).sum();
                let step = if df.round_step > 0.0 { df.round_step } else { 0.1 };
                let raw = (df.base_fare + transit_km * df.per_km).clamp(df.min_fare, df.max_fare);
                let rounded = (raw / step).round() * step;
                let rounded = (rounded * 100.0).round() / 100.0;
                authority = df.authority.clone();
                product_name = df.product_name.clone();
                regular_fare = rounded;
                reduced_fare = df.reduced_multiplier.map(|m| {
                    let r = ((rounded * m) / step).round() * step;
                    (r * 100.0).round() / 100.0
                });
                valid_until_iso = resolve_validity_until(first_iso, &df.validity);
                validity_label = df.validity_label.clone();
                is_estimate = true;
                if let Some(prefix) = &df.zones_prefix {
                    zones.push(prefix.clone());
                    zone_tones.push("red".to_string());
                }
                for g in &groups_seen {
                    zones.push(g.clone());
                    zone_tones.push("red".to_string());
                }
                zones_summary = df.zones_summary.clone();
                extra_steps.extend(df.extra_steps.clone());
            }
        }

        payment_steps.extend(self.default_steps.clone());

        for cond in &self.conditional_steps {
            let mut ok = true;
            if !cond.when_modes_any.is_empty() {
                ok &= transit_legs
                    .iter()
                    .any(|l| cond.when_modes_any.iter().any(|m| m == &l.mode));
            }
            if !cond.when_modes_only.is_empty() {
                ok &= transit_legs
                    .iter()
                    .all(|l| cond.when_modes_only.iter().any(|m| m == &l.mode));
            }
            if !cond.when_operators_any.is_empty() {
                ok &= transit_legs.iter().any(|l| {
                    l.operator
                        .as_deref()
                        .map(|op| {
                            let opl = op.to_lowercase();
                            cond.when_operators_any.iter().any(|kw| opl.contains(kw.as_str()))
                        })
                        .unwrap_or(false)
                });
            }
            if ok {
                if cond.mark_estimate {
                    is_estimate = true;
                }
                payment_steps.extend(cond.steps.clone());
            }
        }

        payment_steps.extend(extra_steps);

        if has_bike {
            if let Some(bike) = &self.bike_share {
                payment_steps.push(bike.composite_step.clone());
                if !links.iter().any(|l| l.url == bike.link.url) {
                    links.push(bike.link.clone());
                }
            }
        }

        TicketingInfo {
            authority,
            product_name,
            currency: self.currency.clone(),
            regular_fare,
            reduced_fare,
            reduced_label: reduced_fare.and_then(|_| self.reduced_label.clone()),
            zones,
            zone_tones,
            zones_summary,
            travel_date,
            valid_from_iso: first_iso.to_string(),
            valid_until_iso,
            validity_label,
            is_estimate,
            payment_steps,
            links,
        }
    }
}

impl TariffRegistry {
    pub fn load_from_dirs(clean_dir: &Path, snapshot_dir: &Path) -> Self {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(env_path) = std::env::var("UMSTIEG_TARIFFS_FILE") {
            let trimmed = env_path.trim();
            if !trimmed.is_empty() {
                candidates.push(PathBuf::from(trimmed));
            }
        }
        if !clean_dir.as_os_str().is_empty() {
            candidates.push(clean_dir.join("tariffs.json"));
        }
        if !snapshot_dir.as_os_str().is_empty() {
            candidates.push(snapshot_dir.join("tariffs.json"));
        }
        candidates.push(PathBuf::from("regions/tariffs.json"));
        candidates.push(PathBuf::from("../regions/tariffs.json"));
        candidates.push(PathBuf::from("/app/regions/tariffs.json"));

        for path in candidates {
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Ok(reg) = serde_json::from_str::<TariffRegistry>(&text) {
                    return reg;
                }
            }
        }
        Self::default()
    }

    pub fn system_for_coords(&self, lat: f64, lon: f64) -> Option<&TariffSystem> {
        self.systems.iter().find(|s| bbox_contains(s.bbox, lat, lon))
    }

    pub fn attach_ticketing(&self, itinerary: &mut Itinerary) {
        let Some((lat, lon)) = itinerary
            .legs
            .iter()
            .find(|l| l.mode != "walk" && l.mode != "shared_bike")
            .or_else(|| itinerary.legs.first())
            .map(|l| (l.from.lat, l.from.lon))
        else {
            return;
        };

        let Some(system) = self.system_for_coords(lat, lon) else {
            itinerary.ticketing = None;
            itinerary.fare_estimate = 0.0;
            itinerary.fare_currency = None;
            return;
        };

        let info = system.build_ticketing(itinerary);
        itinerary.fare_estimate = info.regular_fare;
        itinerary.fare_currency = if info.regular_fare > 0.0 {
            Some(info.currency.clone())
        } else {
            None
        };
        itinerary.ticketing = Some(info);
    }
}
