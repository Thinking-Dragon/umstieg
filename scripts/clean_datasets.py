from __future__ import annotations

import argparse
import csv
import datetime as dt
import io
import json
import math
import os
import re
import time
import unicodedata
import zipfile
from collections import Counter, defaultdict
from pathlib import Path
from typing import Any
from zoneinfo import ZoneInfo

PRIMARY_GTFS_FEED = "mdb-3619"
FLEX_GTFS_FEED = "mdb-2053"

TIER2_GTFS_FEEDS: list[str] = [
    "tdg-76779",
    "tdg-80437",
    "tdg-80964",
    "mdb-2393",
    "mdb-768",
    "mdb-1089",
    "mdb-3718",
    "mdb-855",
    "mdb-3749",
    "mdb-3782",
    "mdb-3573",
    "mdb-3107",
    "tdg-52605",
    "mdb-3483",
    "mdb-1077",
]

EXCLUDED_GTFS_FEEDS: dict[str, str] = {
    "mdb-2898": "inactive — superseded 2026 Swiss timetable (replaced by mdb-3619)",
    "mdb-1970": "inactive — expired 2025 (Shuttler)",
    "mdb-2138": "inactive — archived ÖBB feed",
    "mdb-1139": "inactive — expired 2019 European rail archive",
    "mdb-1258": "inactive — expired 2023 Pays de la Loire feed",
    "mdb-1832": "inactive — expired 2025 ZSSK Slovakia feed",
    "tdg-81585": "inactive — archived Pays de Gex feed",
    "mdb-769": "redundant — Baden-Württemberg sub-aggregate superseded by mdb-2393 (NVBW)",
    "mdb-770": "redundant — Baden-Württemberg sub-aggregate superseded by mdb-2393 (NVBW)",
    "mdb-771": "redundant — Baden-Württemberg sub-aggregate superseded by mdb-2393 (NVBW)",
    "mdb-900": "redundant — Baden-Württemberg sub-aggregate superseded by mdb-2393 (NVBW)",
    "tdg-79818": "no Swiss stops — Pays de la Loire aggregate has 0 stops inside Switzerland",
}

SHAREDMOBILITY_FALLBACK_PROVIDERS: set[str] = {
    "2em_cars",
    "publibike",
    "sponti",
    "lime_wetzikon",
    "lime_winterthur",
    "bird-platform-partner-jmfleets-bulle",
    "bird-platform-partner-jmfleetswl-biel",
}

CH_POLYGON: list[tuple[float, float]] = [
    (46.13, 5.94), (46.23, 5.95), (46.30, 6.07), (46.46, 6.08),
    (46.63, 6.13), (46.84, 6.45), (47.08, 6.66), (47.29, 6.84),
    (47.50, 7.00), (47.46, 7.36), (47.59, 7.55), (47.61, 7.72),
    (47.54, 7.90), (47.61, 8.20), (47.78, 8.48), (47.82, 8.65),
    (47.69, 8.88), (47.66, 9.18), (47.52, 9.52), (47.49, 9.66),
    (47.27, 9.59), (47.06, 9.62), (47.05, 9.95), (46.97, 10.46),
    (46.85, 10.51), (46.53, 10.50), (46.44, 10.16), (46.22, 10.16),
    (46.32, 9.94), (46.35, 9.54), (46.49, 9.25), (46.18, 9.22),
    (45.98, 9.08), (45.81, 9.04), (45.82, 8.92), (45.95, 8.85),
    (46.11, 8.70), (46.14, 8.40), (46.35, 8.40), (46.18, 8.15),
    (45.92, 7.95), (45.86, 7.50), (45.84, 7.05), (46.02, 6.88),
    (46.22, 6.80), (46.39, 6.80), (46.41, 6.50), (46.26, 6.26),
    (46.13, 6.15),
]
CH_LAT_MIN, CH_LAT_MAX = 45.80, 47.83
CH_LON_MIN, CH_LON_MAX = 5.93, 10.52

GBFS_BBOX = (45.60, 48.05, 5.75, 10.75)

MODE_BITS: dict[str, int] = {
    "high_speed_rail": 0,
    "intercity_rail": 1,
    "regional_rail": 2,
    "suburban_rail": 3,
    "rack_rail": 4,
    "metro": 5,
    "tram": 6,
    "bus": 7,
    "coach": 8,
    "demand_responsive": 9,
    "ferry": 10,
    "cable_car": 11,
    "funicular": 12,
    "other": 13,
}

COARSE_MODE: dict[str, str] = {
    "high_speed_rail": "rail",
    "intercity_rail": "rail",
    "regional_rail": "rail",
    "suburban_rail": "rail",
    "rack_rail": "rail",
    "metro": "rail",
    "tram": "tram",
    "bus": "bus",
    "coach": "bus",
    "demand_responsive": "flex",
    "ferry": "ferry",
    "cable_car": "lift",
    "funicular": "lift",
    "other": "other",
}

def map_route_type(raw_type: str) -> str:

    s = (raw_type or "").strip()
    if not s:
        return "other"
    try:
        code = int(s)
    except ValueError:
        return "other"

    std_map = {
        0: "tram",
        1: "metro",
        2: "regional_rail",
        3: "bus",
        4: "ferry",
        5: "tram",
        6: "cable_car",
        7: "funicular",
        11: "bus",
        12: "regional_rail",
    }
    if code in std_map:
        return std_map[code]

    if code == 101:
        return "high_speed_rail"
    if code in (102, 103, 104, 105):
        return "intercity_rail"
    if code == 109:
        return "suburban_rail"
    if code == 116:
        return "rack_rail"
    if 100 <= code <= 199:
        return "regional_rail"
    if 200 <= code <= 299:
        return "coach"
    if 400 <= code <= 499:
        return "metro"
    if code == 715 or (1500 <= code <= 1599):
        return "demand_responsive"
    if 700 <= code <= 799 or 800 <= code <= 899:
        return "bus"
    if 900 <= code <= 999:
        return "tram"
    if 1000 <= code <= 1099 or 1200 <= code <= 1299:
        return "ferry"
    if 1300 <= code <= 1399:
        return "cable_car"
    if 1400 <= code <= 1499:
        return "funicular"
    return "other"

def point_in_switzerland(lat: float, lon: float) -> bool:

    if not (CH_LAT_MIN <= lat <= CH_LAT_MAX and CH_LON_MIN <= lon <= CH_LON_MAX):
        return False
    inside = False
    n = len(CH_POLYGON)
    j = n - 1
    for i in range(n):
        yi, xi = CH_POLYGON[i]
        yj, xj = CH_POLYGON[j]
        if ((yi > lat) != (yj > lat)) and (
            lon < (xj - xi) * (lat - yi) / (yj - yi + 1e-15) + xi
        ):
            inside = not inside
        j = i
    return inside

def haversine_m(lat1: float, lon1: float, lat2: float, lon2: float) -> float:

    r = 6371000.0
    p1 = math.radians(lat1)
    p2 = math.radians(lat2)
    dp = p2 - p1
    dl = math.radians(lon2 - lon1)
    a = math.sin(dp * 0.5) ** 2 + math.cos(p1) * math.cos(p2) * math.sin(dl * 0.5) ** 2
    return 2.0 * r * math.asin(min(1.0, math.sqrt(a)))

_NON_ALNUM_RE = re.compile(r"[^a-z0-9]+")
_STATION_TOKENS = {
    "hauptbahnhof": "hb",
    "hbf": "hb",
    "bahnhof": "bhf",
    "gare": "bhf",
    "stazione": "bhf",
    "staziun": "bhf",
    "station": "bhf",
    "sbb": "",
    "cff": "",
    "ffs": "",
    "fs": "",
    "db": "",
    "bstg": "",
    "gleis": "",
    "quai": "",
    "kante": "",
}

def normalize_name(name: str) -> str:

    s = unicodedata.normalize("NFKD", (name or "").lower())
    s = "".join(ch for ch in s if not unicodedata.combining(ch))
    s = s.replace("ß", "ss")
    tokens = [t for t in _NON_ALNUM_RE.split(s) if t]
    out = []
    for t in tokens:
        mapped = _STATION_TOKENS.get(t, t)
        if mapped:
            out.append(mapped)
    return " ".join(out)

def dice_similarity(a: str, b: str) -> float:

    if not a or not b:
        return 0.0
    if a == b:
        return 1.0
    if a in b or b in a:
        shorter = min(len(a), len(b))
        longer = max(len(a), len(b))
        if shorter >= 4 and shorter / longer >= 0.55:
            return 0.90
    if len(a) < 2 or len(b) < 2:
        return 0.0
    ba = Counter(a[i : i + 2] for i in range(len(a) - 1))
    bb = Counter(b[i : i + 2] for i in range(len(b) - 1))
    inter = sum((ba & bb).values())
    return (2.0 * inter) / (len(a) - 1 + len(b) - 1)

def parse_gtfs_time(val: str) -> int | None:

    s = (val or "").strip()
    if not s:
        return None
    parts = s.split(":")
    if len(parts) != 3:
        return None
    try:
        h = int(parts[0])
        m = int(parts[1])
        sec = int(parts[2])
        if h < 0 or m < 0 or sec < 0 or m >= 60 or sec >= 60:
            return None
        return h * 3600 + m * 60 + sec
    except ValueError:
        return None

def parse_date_yyyymmdd(val: str) -> dt.date | None:
    s = (val or "").strip()
    if len(s) != 8 or not s.isdigit():
        return None
    try:
        return dt.date(int(s[0:4]), int(s[4:6]), int(s[6:8]))
    except ValueError:
        return None

def compute_tz_offset_to_zurich_s(tz_name: str, ref_date: dt.date) -> int:

    if not tz_name or tz_name == "Europe/Zurich":
        return 0
    try:
        zurich = ZoneInfo("Europe/Zurich")
        other = ZoneInfo(tz_name)
        noon = dt.datetime(ref_date.year, ref_date.month, ref_date.day, 12, 0, 0)
        z_off = noon.replace(tzinfo=zurich).utcoffset()
        o_off = noon.replace(tzinfo=other).utcoffset()
        if z_off is None or o_off is None:
            return 0
        return int((z_off - o_off).total_seconds())
    except Exception:
        return 0

def open_zip_csv(zf: zipfile.ZipFile, name_map: dict[str, str], filename: str):

    if filename not in name_map:
        return None
    raw = zf.open(name_map[filename])
    text = io.TextIOWrapper(raw, encoding="utf-8-sig", errors="replace", newline="")
    reader = csv.reader(text)
    try:
        header = [h.strip() for h in next(reader)]
    except StopIteration:
        return None
    return header, reader, raw

class SpatialGrid:

    def __init__(self, cell_lat: float = 0.002, cell_lon: float = 0.003):
        self.cell_lat = cell_lat
        self.cell_lon = cell_lon
        self.cells: dict[tuple[int, int], list[int]] = defaultdict(list)

    def _key(self, lat: float, lon: float) -> tuple[int, int]:
        return int(math.floor(lat / self.cell_lat)), int(math.floor(lon / self.cell_lon))

    def insert(self, item_id: int, lat: float, lon: float) -> None:
        self.cells[self._key(lat, lon)].append(item_id)

    def query_radius(self, lat: float, lon: float, radius_m: float) -> list[int]:
        d_lat = int(math.ceil((radius_m / 111000.0) / self.cell_lat)) + 1
        d_lon = int(math.ceil((radius_m / 75000.0) / self.cell_lon)) + 1
        cy, cx = self._key(lat, lon)
        out: list[int] = []
        for y in range(cy - d_lat, cy + d_lat + 1):
            for x in range(cx - d_lon, cx + d_lon + 1):
                bucket = self.cells.get((y, x))
                if bucket:
                    out.extend(bucket)
        return out

class CalendarRegistry:

    def __init__(self, horizon_start: dt.date, horizon_end: dt.date):
        self.horizon_start = horizon_start
        self.horizon_end = horizon_end
        self.num_days = (horizon_end - horizon_start).days + 1
        self.mask_to_id: dict[int, int] = {}
        self.services: list[tuple[int, dt.date, dt.date, int, int]] = []

    def load_feed_services(
        self, zf: zipfile.ZipFile, name_map: dict[str, str]
    ) -> dict[str, int]:

        masks: dict[str, int] = defaultdict(int)
        h_start = self.horizon_start
        h_end = self.horizon_end

        cal = open_zip_csv(zf, name_map, "calendar.txt")
        if cal is not None:
            hdr, reader, raw = cal
            idx = {h: i for i, h in enumerate(hdr)}
            day_cols = [
                idx.get(d, -1)
                for d in ("monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday")
            ]
            si_i = idx.get("service_id", -1)
            sd_i = idx.get("start_date", -1)
            ed_i = idx.get("end_date", -1)
            if si_i >= 0 and sd_i >= 0 and ed_i >= 0:
                for row in reader:
                    if len(row) <= max(si_i, sd_i, ed_i):
                        continue
                    sid = row[si_i].strip()
                    sd = parse_date_yyyymmdd(row[sd_i])
                    ed = parse_date_yyyymmdd(row[ed_i])
                    if not sid or sd is None or ed is None:
                        continue
                    wmask = 0
                    for wd, ci in enumerate(day_cols):
                        if ci >= 0 and ci < len(row) and row[ci].strip() == "1":
                            wmask |= 1 << wd
                    if wmask == 0:

                        masks.setdefault(sid, 0)
                        continue
                    cur = max(sd, h_start)
                    end = min(ed, h_end)
                    if cur > end:
                        continue
                    bit = 0
                    offset = (cur - h_start).days
                    wd = cur.weekday()
                    days_span = (end - cur).days + 1
                    for _ in range(days_span):
                        if wmask & (1 << wd):
                            bit |= 1 << offset
                        offset += 1
                        wd = (wd + 1) % 7
                    masks[sid] |= bit
            raw.close()

        cd = open_zip_csv(zf, name_map, "calendar_dates.txt")
        if cd is not None:
            hdr, reader, raw = cd
            idx = {h: i for i, h in enumerate(hdr)}
            si_i = idx.get("service_id", -1)
            dt_i = idx.get("date", -1)
            ex_i = idx.get("exception_type", -1)
            if si_i >= 0 and dt_i >= 0 and ex_i >= 0:

                date_offset_cache: dict[str, int] = {}
                for row in reader:
                    if len(row) <= max(si_i, dt_i, ex_i):
                        continue
                    dstr = row[dt_i].strip()
                    off = date_offset_cache.get(dstr)
                    if off is None:
                        dobj = parse_date_yyyymmdd(dstr)
                        if dobj is None or dobj < h_start or dobj > h_end:
                            off = -1
                        else:
                            off = (dobj - h_start).days
                        date_offset_cache[dstr] = off
                    if off < 0:
                        continue
                    sid = row[si_i].strip()
                    ex = row[ex_i].strip()
                    if ex == "1":
                        masks[sid] |= 1 << off
                    elif ex == "2":
                        masks[sid] &= ~(1 << off)
            raw.close()

        mapping: dict[str, int] = {}
        for raw_sid, mask in masks.items():
            if mask == 0:
                continue
            cid = self.mask_to_id.get(mask)
            if cid is None:
                cid = len(self.services)
                self.mask_to_id[mask] = cid

                low_bit = (mask & -mask).bit_length() - 1
                high_bit = mask.bit_length() - 1
                first_d = h_start + dt.timedelta(days=low_bit)
                last_d = h_start + dt.timedelta(days=high_bit)
                self.services.append((cid, first_d, last_d, mask.bit_count(), mask))
            mapping[raw_sid] = cid
        return mapping

    def get_mask(self, service_id: int) -> int:
        return self.services[service_id][4]

    def write_csv(self, out_path: Path) -> None:
        hex_len = (self.num_days + 3) // 4
        with open(out_path, "w", encoding="utf-8", newline="") as f:
            w = csv.writer(f)
            w.writerow(["service_id", "start_date", "end_date", "active_day_count", "active_days_hex"])
            for sid, sd, ed, cnt, mask in self.services:
                w.writerow([sid, sd.isoformat(), ed.isoformat(), cnt, f"{mask:0{hex_len}x}"])

_UIC_7_RE = re.compile(r"^(?:7[0-9]|8[0-8])\d{5}$")
_TRENITALIA_UIC_RE = re.compile(r":(\d{7,9})$")

def extract_base_sloid(raw_id: str) -> str:

    s = (raw_id or "").strip()
    if s.startswith("Parent"):
        s = s[6:]
    if s.startswith("ch:1:sloid:"):
        parts = s.split(":")
        if len(parts) >= 4:
            return ":".join(parts[:4])
    return ""

def extract_didok_uic(raw_id: str, raw_didok: str = "") -> str:

    d = (raw_didok or "").strip()
    if _UIC_7_RE.match(d):
        return d
    s = (raw_id or "").strip()
    if s.startswith("Parent"):
        s = s[6:]
    if _UIC_7_RE.match(s):
        return s

    m = _TRENITALIA_UIC_RE.search(s)
    if m:
        digits = m.group(1)
        if len(digits) == 7 and _UIC_7_RE.match(digits):
            return digits
        if len(digits) == 9 and digits[:2] in ("83", "85", "80", "81", "87"):
            cand = digits[:2] + digits[4:]
            if _UIC_7_RE.match(cand):
                return cand
    return ""

class StopRegistry:

    def __init__(self):

        self.stations: list[dict[str, Any]] = []

        self.stops: list[dict[str, Any]] = []

        self.source_map: dict[tuple[str, str], tuple[int, int, str]] = {}

        self.sloid_to_station: dict[str, int] = {}
        self.ifopt_to_station: dict[str, int] = {}
        self.didok_to_station: dict[str, int] = {}
        self.grid = SpatialGrid(cell_lat=0.002, cell_lon=0.003)
        self.match_counts: Counter[str] = Counter()

    def _create_station(
        self,
        name: str,
        lat: float,
        lon: float,
        didok: str = "",
        sloid: str = "",
        ifopt: str = "",
        in_ch: bool = False,
    ) -> int:
        stid = len(self.stations)
        norm = normalize_name(name)
        st = {
            "station_id": stid,
            "name": name,
            "norm_name": norm,
            "lat": lat,
            "lon": lon,
            "didok": didok,
            "sloid": sloid,
            "in_switzerland": in_ch or didok.startswith("85") or sloid.startswith("ch:") or point_in_switzerland(lat, lon),
            "default_min_transfer_s": 0,
            "modes_mask": 0,
            "_lat_sum": lat,
            "_lon_sum": lon,
            "_cnt": 1,
        }
        self.stations.append(st)
        self.grid.insert(stid, lat, lon)
        if sloid and sloid not in self.sloid_to_station:
            self.sloid_to_station[sloid] = stid
        if ifopt and ifopt not in self.ifopt_to_station:
            self.ifopt_to_station[ifopt] = stid
        if didok and didok not in self.didok_to_station:
            self.didok_to_station[didok] = stid
        return stid

    def _add_stop(
        self,
        feed_id: str,
        raw_stop_id: str,
        station_id: int,
        name: str,
        lat: float,
        lon: float,
        platform_code: str,
        wheelchair: str,
        match_stage: str,
    ) -> int:
        key = (feed_id, raw_stop_id)
        if key in self.source_map:
            return self.source_map[key][0]
        stop_id = len(self.stops)
        self.stops.append(
            {
                "stop_id": stop_id,
                "station_id": station_id,
                "name": name,
                "lat": lat,
                "lon": lon,
                "platform_code": platform_code,
                "wheelchair_boarding": wheelchair,
            }
        )
        self.source_map[key] = (stop_id, station_id, match_stage)
        self.match_counts[match_stage] += 1
        return stop_id

    def ingest_primary_mdb3619(self, zf: zipfile.ZipFile, name_map: dict[str, str]) -> None:

        opened = open_zip_csv(zf, name_map, "stops.txt")
        assert opened is not None, "mdb-3619 missing stops.txt"
        hdr, reader, raw = opened
        idx = {h: i for i, h in enumerate(hdr)}

        rows = []
        parent_rows: dict[str, dict[str, str]] = {}
        for r in reader:
            row = {h: (r[i].strip() if i < len(r) else "") for h, i in idx.items()}
            try:
                lat = float(row.get("stop_lat", ""))
                lon = float(row.get("stop_lon", ""))
            except ValueError:
                continue
            row["_lat"] = lat
            row["_lon"] = lon
            if row.get("location_type") == "1" or row.get("stop_id", "").startswith("Parent"):
                parent_rows[row["stop_id"]] = row
            rows.append(row)
        raw.close()

        parent_id_to_stid: dict[str, int] = {}
        for pid, prow in parent_rows.items():
            didok = extract_didok_uic(pid, prow.get("didok", ""))
            sloid = extract_base_sloid(pid) or extract_base_sloid(prow.get("original_stop_id", ""))

            stid = self.didok_to_station.get(didok) if didok else None
            if stid is None and sloid:
                stid = self.sloid_to_station.get(sloid)
            if stid is None:
                stid = self._create_station(
                    name=prow.get("stop_name", ""),
                    lat=prow["_lat"],
                    lon=prow["_lon"],
                    didok=didok,
                    sloid=sloid,
                )
            else:
                if sloid and sloid not in self.sloid_to_station:
                    self.sloid_to_station[sloid] = stid
                if didok and didok not in self.didok_to_station:
                    self.didok_to_station[didok] = stid
            parent_id_to_stid[pid] = stid

        for row in rows:
            raw_id = row["stop_id"]
            pid = row.get("parent_station", "")
            didok = extract_didok_uic(raw_id, row.get("didok", ""))
            sloid = extract_base_sloid(raw_id) or extract_base_sloid(row.get("original_stop_id", ""))

            stid = parent_id_to_stid.get(raw_id) or parent_id_to_stid.get(pid)
            if stid is None and sloid:
                stid = self.sloid_to_station.get(sloid)
            if stid is None and didok:
                stid = self.didok_to_station.get(didok)
            if stid is None:
                stid = self._create_station(
                    name=row.get("stop_name", ""),
                    lat=row["_lat"],
                    lon=row["_lon"],
                    didok=didok,
                    sloid=sloid,
                )
            else:
                if sloid and sloid not in self.sloid_to_station:
                    self.sloid_to_station[sloid] = stid
                if didok and didok not in self.didok_to_station:
                    self.didok_to_station[didok] = stid

            if raw_id.startswith("ch:1:sloid:"):
                self.ifopt_to_station.setdefault(raw_id, stid)

            self._add_stop(
                feed_id=PRIMARY_GTFS_FEED,
                raw_stop_id=raw_id,
                station_id=stid,
                name=row.get("stop_name", ""),
                lat=row["_lat"],
                lon=row["_lon"],
                platform_code=row.get("platform_code", ""),
                wheelchair=row.get("wheelchair_boarding", ""),
                match_stage="primary",
            )

    def resolve_or_create_stop(
        self,
        feed_id: str,
        raw_stop_id: str,
        name: str,
        lat: float,
        lon: float,
        platform_code: str = "",
        wheelchair: str = "",
        raw_didok: str = "",
        raw_ifopt: str = "",
        raw_orig_id: str = "",
        parent_station_id: int | None = None,
        prefer_rail_radius: bool = False,
    ) -> tuple[int, int, str]:

        key = (feed_id, raw_stop_id)
        if key in self.source_map:
            return self.source_map[key]

        stid: int | None = None
        stage = "new_station"

        sloid = extract_base_sloid(raw_stop_id) or extract_base_sloid(raw_orig_id)
        for cand in (raw_stop_id, raw_orig_id, raw_ifopt):
            if cand and cand in self.ifopt_to_station:
                stid = self.ifopt_to_station[cand]
                stage = "exact_sloid"
                break
        if stid is None and sloid and sloid in self.sloid_to_station:
            stid = self.sloid_to_station[sloid]
            stage = "exact_sloid"

        didok = extract_didok_uic(raw_stop_id, raw_didok)
        if stid is None and didok and didok in self.didok_to_station:
            stid = self.didok_to_station[didok]
            stage = "exact_didok"

        if stid is None and parent_station_id is not None:
            stid = parent_station_id
            stage = "parent_station"

        if stid is None:
            radius = 350.0 if prefer_rail_radius else 180.0
            norm = normalize_name(name)
            best_score = 0.0
            best_stid: int | None = None
            for cand_stid in self.grid.query_radius(lat, lon, radius):
                st = self.stations[cand_stid]
                dist = haversine_m(lat, lon, st["lat"], st["lon"])
                if dist > radius:
                    continue
                sim = dice_similarity(norm, st["norm_name"])

                min_sim = 0.72 if dist <= 40.0 else 0.85
                if sim >= min_sim:
                    score = sim - (dist / (radius * 4.0))
                    if score > best_score:
                        best_score = score
                        best_stid = cand_stid
            if best_stid is not None:
                stid = best_stid
                stage = "spatial_name"

        if stid is None:
            stid = self._create_station(
                name=name,
                lat=lat,
                lon=lon,
                didok=didok,
                sloid=sloid,
                ifopt=raw_ifopt,
            )
            stage = "new_station"
        else:
            if sloid and sloid not in self.sloid_to_station:
                self.sloid_to_station[sloid] = stid
            if didok and didok not in self.didok_to_station:
                self.didok_to_station[didok] = stid

        stop_id = self._add_stop(
            feed_id=feed_id,
            raw_stop_id=raw_stop_id,
            station_id=stid,
            name=name,
            lat=lat,
            lon=lon,
            platform_code=platform_code,
            wheelchair=wheelchair,
            match_stage=stage,
        )
        return stop_id, stid, stage

    def mark_station_mode(self, station_id: int, mode: str) -> None:
        bit = MODE_BITS.get(mode, MODE_BITS["other"])
        self.stations[station_id]["modes_mask"] |= 1 << bit

    def is_swiss_station(self, station_id: int) -> bool:
        return bool(self.stations[station_id]["in_switzerland"])

    def write_csvs(self, clean_dir: Path) -> None:

        rail_mask = (
            (1 << MODE_BITS["high_speed_rail"])
            | (1 << MODE_BITS["intercity_rail"])
            | (1 << MODE_BITS["regional_rail"])
            | (1 << MODE_BITS["suburban_rail"])
        )
        with open(clean_dir / "stations.csv", "w", encoding="utf-8", newline="") as f:
            w = csv.writer(f)
            w.writerow([
                "station_id", "name", "lat", "lon", "didok", "sloid",
                "in_switzerland", "default_min_transfer_s", "modes_mask",
            ])
            for st in self.stations:
                dmt = st["default_min_transfer_s"]
                if dmt <= 0:
                    dmt = 180 if (st["modes_mask"] & rail_mask) else 120
                w.writerow([
                    st["station_id"],
                    st["name"],
                    f"{st['lat']:.7f}",
                    f"{st['lon']:.7f}",
                    st["didok"],
                    st["sloid"],
                    1 if st["in_switzerland"] else 0,
                    dmt,
                    st["modes_mask"],
                ])

        with open(clean_dir / "stops.csv", "w", encoding="utf-8", newline="") as f:
            w = csv.writer(f)
            w.writerow([
                "stop_id", "station_id", "name", "lat", "lon",
                "platform_code", "wheelchair_boarding",
            ])
            for sp in self.stops:
                w.writerow([
                    sp["stop_id"],
                    sp["station_id"],
                    sp["name"],
                    f"{sp['lat']:.7f}",
                    f"{sp['lon']:.7f}",
                    sp["platform_code"],
                    sp["wheelchair_boarding"],
                ])

        with open(clean_dir / "stop_source_map.csv", "w", encoding="utf-8", newline="") as f:
            w = csv.writer(f)
            w.writerow(["feed_id", "raw_stop_id", "stop_id", "station_id", "match_stage"])
            for (fid, rsid), (stop_id, stid, stage) in sorted(self.source_map.items()):
                w.writerow([fid, rsid, stop_id, stid, stage])

class TimetableCleaner:

    def __init__(self, clean_dir: Path, cal_reg: CalendarRegistry, stop_reg: StopRegistry, ref_date: dt.date):
        self.clean_dir = clean_dir
        self.cal_reg = cal_reg
        self.stop_reg = stop_reg
        self.ref_date = ref_date

        self.agencies: list[dict[str, Any]] = []
        self.agency_map: dict[tuple[str, str], int] = {}

        self.routes: list[dict[str, Any]] = []
        self.route_map: dict[tuple[str, str], int] = {}
        self.route_mode: dict[int, str] = {}

        self.pattern_key_to_id: dict[tuple, int] = {}
        self.line_patterns: list[tuple[int, int, str, str, tuple[int, ...], tuple[int, ...], tuple[int, ...]]] = []

        self.trips: list[dict[str, Any]] = []

        self.trip_id_map: dict[tuple[str, str], int] = {}
        self.trip_aliases: list[tuple[str, str, int]] = []

        self.frequencies: list[tuple[int, int, int, int, int]] = []

        self.ch_trip_sig: dict[tuple, list[tuple[int, int, int]]] = defaultdict(list)

        self.explicit_transfers: list[dict[str, Any]] = []
        self.intra_station_times: dict[int, list[int]] = defaultdict(list)
        self.forbidden_station_pairs: set[tuple[int, int]] = set()
        self.explicit_station_walk: dict[tuple[int, int], int] = {}

        self._st_file = open(clean_dir / "stop_times.csv", "w", encoding="utf-8", newline="")
        self._st_writer = csv.writer(self._st_file)
        self._st_writer.writerow([
            "trip_id", "stop_seq", "station_id", "stop_id",
            "arrival_s", "departure_s", "pickup_type", "drop_off_type",
        ])

        self.stats: dict[str, Any] = {
            "stop_times_written": 0,
            "trips_written": 0,
            "trips_deduplicated": 0,
            "trips_dropped_invalid": 0,
            "per_feed": {},
        }

    def close(self) -> None:
        self._st_file.close()

    def _intern_pattern(
        self,
        route_id: int,
        direction_id: str,
        mode: str,
        st_ids: tuple[int, ...],
        pickups: tuple[int, ...],
        dropoffs: tuple[int, ...],
    ) -> int:
        key = (route_id, direction_id, st_ids, pickups, dropoffs)
        pid = self.pattern_key_to_id.get(key)
        if pid is None:
            pid = len(self.line_patterns)
            self.pattern_key_to_id[key] = pid
            self.line_patterns.append((pid, route_id, direction_id, mode, st_ids, pickups, dropoffs))
        return pid

    def _load_agencies_and_routes(
        self, feed_id: str, zf: zipfile.ZipFile, name_map: dict[str, str]
    ) -> tuple[dict[str, int], dict[str, tuple[int, str, int]]]:

        local_agency_tz: dict[str, int] = {}
        local_agency_id: dict[str, int] = {}
        default_tz_off = 0

        ag = open_zip_csv(zf, name_map, "agency.txt")
        if ag is not None:
            hdr, reader, raw = ag
            idx = {h: i for i, h in enumerate(hdr)}
            for r in reader:
                raw_aid = r[idx["agency_id"]].strip() if "agency_id" in idx and idx["agency_id"] < len(r) else ""
                name = r[idx["agency_name"]].strip() if "agency_name" in idx and idx["agency_name"] < len(r) else ""
                tz = r[idx["agency_timezone"]].strip() if "agency_timezone" in idx and idx["agency_timezone"] < len(r) else "Europe/Zurich"
                off = compute_tz_offset_to_zurich_s(tz, self.ref_date)
                default_tz_off = off
                local_agency_tz[raw_aid] = off
                aid = len(self.agencies)
                self.agencies.append({
                    "agency_id": aid,
                    "feed_id": feed_id,
                    "raw_agency_id": raw_aid,
                    "name": name,
                    "timezone": tz,
                })
                self.agency_map[(feed_id, raw_aid)] = aid
                local_agency_id[raw_aid] = aid
            raw.close()

        default_aid = next(iter(local_agency_id.values()), 0)

        local_routes: dict[str, tuple[int, str, int]] = {}
        rt = open_zip_csv(zf, name_map, "routes.txt")
        if rt is not None:
            hdr, reader, raw = rt
            idx = {h: i for i, h in enumerate(hdr)}
            for r in reader:
                def g(col: str) -> str:
                    i = idx.get(col, -1)
                    return r[i].strip() if 0 <= i < len(r) else ""

                raw_rid = g("route_id")
                raw_aid = g("agency_id")
                aid = local_agency_id.get(raw_aid, default_aid)
                tz_off = local_agency_tz.get(raw_aid, default_tz_off)
                raw_rt = g("route_type")
                mode = map_route_type(raw_rt)
                cid = len(self.routes)
                self.routes.append({
                    "route_id": cid,
                    "agency_id": aid,
                    "feed_id": feed_id,
                    "raw_route_id": raw_rid,
                    "short_name": g("route_short_name"),
                    "long_name": g("route_long_name"),
                    "mode": mode,
                    "raw_route_type": raw_rt,
                    "color": g("route_color"),
                })
                self.route_map[(feed_id, raw_rid)] = cid
                self.route_mode[cid] = mode
                local_routes[raw_rid] = (cid, mode, tz_off)
            raw.close()

        return local_agency_id, local_routes

    def _load_frequencies_raw(self, zf: zipfile.ZipFile, name_map: dict[str, str]) -> dict[str, list[tuple[int, int, int, int]]]:
        freqs: dict[str, list[tuple[int, int, int, int]]] = defaultdict(list)
        fr = open_zip_csv(zf, name_map, "frequencies.txt")
        if fr is None:
            return freqs
        hdr, reader, raw = fr
        idx = {h: i for i, h in enumerate(hdr)}
        for r in reader:
            def g(col: str) -> str:
                i = idx.get(col, -1)
                return r[i].strip() if 0 <= i < len(r) else ""
            tid = g("trip_id")
            st = parse_gtfs_time(g("start_time"))
            et = parse_gtfs_time(g("end_time"))
            try:
                hw = int(g("headway_secs"))
            except ValueError:
                continue
            ex = 1 if g("exact_times") == "1" else 0
            if tid and st is not None and et is not None and hw > 0 and et >= st:
                freqs[tid].append((st, et, hw, ex))
        raw.close()
        return freqs

    def _emit_trip(
        self,
        feed_id: str,
        raw_trip_id: str,
        trip_meta: dict[str, str],
        route_id: int,
        mode: str,
        service_id: int,
        tz_off: int,
        rows: list[tuple[int, int, int, int | None, int | None, int, int]],
        raw_freqs: list[tuple[int, int, int, int]],
        is_primary: bool,
    ) -> bool:

        if len(rows) < 2:
            self.stats["trips_dropped_invalid"] += 1
            return False

        rows.sort(key=lambda x: x[0])

        clean_rows: list[tuple[int, int, int, int, int, int]] = []

        times_arr = [r[3] for r in rows]
        times_dep = [r[4] for r in rows]

        for i in range(len(rows)):
            if times_arr[i] is None and times_dep[i] is not None:
                times_arr[i] = times_dep[i]
            elif times_dep[i] is None and times_arr[i] is not None:
                times_dep[i] = times_arr[i]

        if times_arr[0] is None or times_dep[-1] is None:
            self.stats["trips_dropped_invalid"] += 1
            return False

        last_known = 0
        for i in range(1, len(rows)):
            if times_arr[i] is not None:
                if i > last_known + 1:
                    t0 = times_dep[last_known]
                    t1 = times_arr[i]
                    assert t0 is not None and t1 is not None
                    span = i - last_known
                    for k in range(last_known + 1, i):
                        interp = int(round(t0 + (t1 - t0) * (k - last_known) / span))
                        times_arr[k] = interp
                        times_dep[k] = interp
                last_known = i

        prev_dep = -1
        for i, (seq, stid, stop_id, _, _, pu, do) in enumerate(rows):
            a = times_arr[i]
            d = times_dep[i]
            if a is None or d is None:
                self.stats["trips_dropped_invalid"] += 1
                return False
            a += tz_off
            d += tz_off
            if a < 0 or d < 0:
                a += 86400
                d += 86400
            if d < a:
                d = a
            if a < prev_dep:

                if prev_dep - a <= 120:
                    a = prev_dep
                    if d < a:
                        d = a
                else:
                    self.stats["trips_dropped_invalid"] += 1
                    return False
            prev_dep = d
            clean_rows.append((i + 1, stid, stop_id, a, d, pu, do))

        coarse = COARSE_MODE.get(mode, "other")
        ch_indices = [i for i, r in enumerate(clean_rows) if self.stop_reg.is_swiss_station(r[1])]
        ch_sig: tuple | None = None
        if ch_indices:
            ch_stations = tuple(clean_rows[i][1] for i in ch_indices)
            first_ch_dep_min = clean_rows[ch_indices[0]][4] // 60
            last_ch_arr_min = clean_rows[ch_indices[-1]][3] // 60
            ch_sig = (ch_stations, first_ch_dep_min, last_ch_arr_min, coarse)

            if not is_primary and ch_sig in self.ch_trip_sig:
                cur_mask = self.cal_reg.get_mask(service_id)
                for ex_tid, ex_sid, ex_len in self.ch_trip_sig[ch_sig]:

                    if (self.cal_reg.get_mask(ex_sid) & cur_mask) and ex_len >= len(clean_rows):
                        self.trip_id_map[(feed_id, raw_trip_id)] = ex_tid
                        self.trip_aliases.append((feed_id, raw_trip_id, ex_tid))
                        self.stats["trips_deduplicated"] += 1
                        return False

        st_ids = tuple(r[1] for r in clean_rows)
        pickups = tuple(r[5] for r in clean_rows)
        dropoffs = tuple(r[6] for r in clean_rows)
        for stid in st_ids:
            self.stop_reg.mark_station_mode(stid, mode)

        direction_id = trip_meta.get("direction_id", "")
        lpid = self._intern_pattern(route_id, direction_id, mode, st_ids, pickups, dropoffs)

        trip_id = len(self.trips)
        self.trips.append({
            "trip_id": trip_id,
            "route_id": route_id,
            "line_pattern_id": lpid,
            "service_id": service_id,
            "direction_id": direction_id,
            "headsign": trip_meta.get("trip_headsign", ""),
            "short_name": trip_meta.get("trip_short_name", ""),
            "bikes_allowed": trip_meta.get("bikes_allowed", ""),
            "wheelchair_accessible": trip_meta.get("wheelchair_accessible", ""),
            "is_frequency_based": 1 if raw_freqs else 0,
            "feed_id": feed_id,
            "raw_trip_id": raw_trip_id,
            "original_trip_id": trip_meta.get("original_trip_id", ""),
        })
        self.trip_id_map[(feed_id, raw_trip_id)] = trip_id

        if ch_sig is not None:
            self.ch_trip_sig[ch_sig].append((trip_id, service_id, len(clean_rows)))

        if raw_freqs:
            for st_s, et_s, hw_s, ex in raw_freqs:
                self.frequencies.append((trip_id, st_s + tz_off, et_s + tz_off, hw_s, ex))

        w = self._st_writer
        for seq, stid, stop_id, a, d, pu, do in clean_rows:
            w.writerow([trip_id, seq, stid, stop_id, a, d, pu, do])
        self.stats["stop_times_written"] += len(clean_rows)
        self.stats["trips_written"] += 1
        return True

    def _ingest_transfers(
        self, feed_id: str, zf: zipfile.ZipFile, name_map: dict[str, str], service_map: dict[str, int]
    ) -> int:
        tr = open_zip_csv(zf, name_map, "transfers.txt")
        if tr is None:
            return 0
        hdr, reader, raw = tr
        idx = {h: i for i, h in enumerate(hdr)}
        kept = 0
        for r in reader:
            def g(col: str) -> str:
                i = idx.get(col, -1)
                return r[i].strip() if 0 <= i < len(r) else ""

            fs_raw = g("from_stop_id")
            ts_raw = g("to_stop_id")
            fs_entry = self.stop_reg.source_map.get((feed_id, fs_raw))
            ts_entry = self.stop_reg.source_map.get((feed_id, ts_raw))
            if fs_entry is None or ts_entry is None:
                continue
            f_stop, f_st, _ = fs_entry
            t_stop, t_st, _ = ts_entry

            tt_raw = g("transfer_type") or "0"
            try:
                tt = int(tt_raw)
            except ValueError:
                tt = 0

            mtt_raw = g("min_transfer_time")
            try:
                mtt = int(mtt_raw) if mtt_raw else -1
            except ValueError:
                mtt = -1

            ft_raw = g("from_trip_id")
            tt_trip_raw = g("to_trip_id")
            f_trip = self.trip_id_map.get((feed_id, ft_raw), -1) if ft_raw else -1
            t_trip = self.trip_id_map.get((feed_id, tt_trip_raw), -1) if tt_trip_raw else -1
            if (ft_raw and f_trip < 0) or (tt_trip_raw and t_trip < 0):
                continue

            sid_raw = g("service_id")
            cid_service = service_map.get(sid_raw, -1) if sid_raw else -1
            if sid_raw and cid_service < 0:
                continue

            if tt == 3:
                self.forbidden_station_pairs.add((f_st, t_st))
            elif tt in (0, 2) and mtt >= 0:
                if f_st == t_st:
                    self.intra_station_times[f_st].append(mtt)
                else:
                    prev = self.explicit_station_walk.get((f_st, t_st))
                    if prev is None or mtt < prev:
                        self.explicit_station_walk[(f_st, t_st)] = mtt

            dist = haversine_m(
                self.stop_reg.stops[f_stop]["lat"],
                self.stop_reg.stops[f_stop]["lon"],
                self.stop_reg.stops[t_stop]["lat"],
                self.stop_reg.stops[t_stop]["lon"],
            )
            self.explicit_transfers.append({
                "from_station_id": f_st,
                "to_station_id": t_st,
                "from_stop_id": f_stop,
                "to_stop_id": t_stop,
                "from_trip_id": f_trip,
                "to_trip_id": t_trip,
                "service_id": cid_service,
                "transfer_type": tt,
                "min_transfer_s": mtt,
                "distance_m": int(round(dist)),
                "source": feed_id,
            })
            kept += 1
        raw.close()
        return kept

    def ingest_primary(self, zip_path: Path) -> None:

        t0 = time.time()
        print(f"[GTFS Primary] Ingesting {PRIMARY_GTFS_FEED} ({zip_path.name})...", flush=True)
        with zipfile.ZipFile(zip_path) as zf:
            nmap = {Path(n).name: n for n in zf.namelist() if not n.endswith("/") and not n.startswith("__MACOSX")}
            self.stop_reg.ingest_primary_mdb3619(zf, nmap)
            service_map = self.cal_reg.load_feed_services(zf, nmap)
            _, local_routes = self._load_agencies_and_routes(PRIMARY_GTFS_FEED, zf, nmap)
            raw_freqs = self._load_frequencies_raw(zf, nmap)

            trips_meta: dict[str, tuple[int, str, int, int, dict[str, str]]] = {}
            tr = open_zip_csv(zf, nmap, "trips.txt")
            assert tr is not None
            hdr, reader, raw = tr
            idx = {h: i for i, h in enumerate(hdr)}
            rid_i = idx["route_id"]
            sid_i = idx["service_id"]
            tid_i = idx["trip_id"]
            opt_cols = [c for c in ("direction_id", "trip_headsign", "trip_short_name", "bikes_allowed", "wheelchair_accessible", "original_trip_id") if c in idx]
            opt_idx = [(c, idx[c]) for c in opt_cols]
            for r in reader:
                raw_sid = r[sid_i].strip()
                cid_sid = service_map.get(raw_sid)
                if cid_sid is None:
                    continue
                rt_info = local_routes.get(r[rid_i].strip())
                if rt_info is None:
                    continue
                raw_tid = r[tid_i].strip()
                meta = {c: (r[ci].strip() if ci < len(r) else "") for c, ci in opt_idx}
                trips_meta[raw_tid] = (rt_info[0], rt_info[1], rt_info[2], cid_sid, meta)
            raw.close()

            st = open_zip_csv(zf, nmap, "stop_times.txt")
            assert st is not None
            hdr, reader, raw = st
            idx = {h: i for i, h in enumerate(hdr)}
            tid_i = idx["trip_id"]
            seq_i = idx["stop_sequence"]
            sid_i = idx["stop_id"]
            arr_i = idx["arrival_time"]
            dep_i = idx["departure_time"]
            pu_i = idx.get("pickup_type", -1)
            do_i = idx.get("drop_off_type", -1)

            source_map = self.stop_reg.source_map
            cur_tid: str | None = None
            cur_rows: list[tuple[int, int, int, int | None, int | None, int, int]] = []
            emitted = 0

            def flush_trip(tid_str: str, buf: list):
                nonlocal emitted
                tinfo = trips_meta.get(tid_str)
                if tinfo is None:
                    return
                route_id, mode, tz_off, cid_sid, meta = tinfo
                if self._emit_trip(
                    PRIMARY_GTFS_FEED, tid_str, meta, route_id, mode, cid_sid, tz_off,
                    buf, raw_freqs.get(tid_str, []), is_primary=True,
                ):
                    emitted += 1

            for r in reader:
                tid = r[tid_i]
                if tid != cur_tid:
                    if cur_tid is not None and cur_rows:
                        flush_trip(cur_tid, cur_rows)
                    cur_tid = tid
                    cur_rows = []
                if tid not in trips_meta:
                    continue
                s_entry = source_map.get((PRIMARY_GTFS_FEED, r[sid_i]))
                if s_entry is None:
                    continue
                stop_id, stid, _ = s_entry
                try:
                    seq = int(r[seq_i])
                except ValueError:
                    continue
                pu = int(r[pu_i]) if 0 <= pu_i < len(r) and r[pu_i].isdigit() else 0
                do = int(r[do_i]) if 0 <= do_i < len(r) and r[do_i].isdigit() else 0
                cur_rows.append((seq, stid, stop_id, parse_gtfs_time(r[arr_i]), parse_gtfs_time(r[dep_i]), pu, do))

            if cur_tid is not None and cur_rows:
                flush_trip(cur_tid, cur_rows)
            raw.close()

            xfers = self._ingest_transfers(PRIMARY_GTFS_FEED, zf, nmap, service_map)
            self.stats["per_feed"][PRIMARY_GTFS_FEED] = {
                "role": "primary",
                "trips_emitted": emitted,
                "transfers_kept": xfers,
                "elapsed_s": round(time.time() - t0, 2),
            }
            print(
                f"  -> {PRIMARY_GTFS_FEED}: {emitted:,} trips, {self.stats['stop_times_written']:,} stop_times, "
                f"{xfers:,} transfers ({time.time()-t0:.1f}s)",
                flush=True,
            )

    def ingest_tier2_feed(self, feed_id: str, zip_path: Path) -> None:

        t0 = time.time()
        with zipfile.ZipFile(zip_path) as zf:
            nmap = {Path(n).name: n for n in zf.namelist() if not n.endswith("/") and not n.startswith("__MACOSX")}
            service_map = self.cal_reg.load_feed_services(zf, nmap)
            if not service_map:
                self.stats["per_feed"][feed_id] = {"role": "tier2", "trips_emitted": 0, "note": "no active services in horizon"}
                return

            _, local_routes = self._load_agencies_and_routes(feed_id, zf, nmap)
            raw_freqs = self._load_frequencies_raw(zf, nmap)

            rail_modes = {"high_speed_rail", "intercity_rail", "regional_rail", "suburban_rail"}
            is_rail_feed = sum(1 for _, m, _ in local_routes.values() if m in rail_modes) >= len(local_routes) * 0.5

            raw_stops: dict[str, dict[str, Any]] = {}
            swiss_raw_stop_ids: set[str] = set()
            sp = open_zip_csv(zf, nmap, "stops.txt")
            if sp is None:
                return
            hdr, reader, raw = sp
            idx = {h: i for i, h in enumerate(hdr)}
            for r in reader:
                row = {h: (r[i].strip() if i < len(r) else "") for h, i in idx.items()}
                try:
                    lat = float(row.get("stop_lat", ""))
                    lon = float(row.get("stop_lon", ""))
                except ValueError:
                    continue
                row["_lat"] = lat
                row["_lon"] = lon
                rsid = row["stop_id"]
                raw_stops[rsid] = row

                didok = extract_didok_uic(rsid, row.get("didok", ""))
                sloid = extract_base_sloid(rsid) or extract_base_sloid(row.get("original_stop_id", ""))
                in_ch = (
                    didok.startswith("85")
                    or sloid.startswith("ch:")
                    or point_in_switzerland(lat, lon)
                )
                if in_ch:
                    swiss_raw_stop_ids.add(rsid)
            raw.close()

            if not swiss_raw_stop_ids:
                self.stats["per_feed"][feed_id] = {"role": "tier2", "trips_emitted": 0, "note": "0 Swiss stops"}
                return

            trips_meta: dict[str, tuple[int, str, int, int, dict[str, str]]] = {}
            tr = open_zip_csv(zf, nmap, "trips.txt")
            if tr is None:
                return
            hdr, reader, raw = tr
            idx = {h: i for i, h in enumerate(hdr)}
            rid_i = idx["route_id"]
            sid_i = idx["service_id"]
            tid_i = idx["trip_id"]
            opt_idx = [(c, idx[c]) for c in ("direction_id", "trip_headsign", "trip_short_name", "bikes_allowed", "wheelchair_accessible", "original_trip_id") if c in idx]
            for r in reader:
                cid_sid = service_map.get(r[sid_i].strip())
                if cid_sid is None:
                    continue
                rt_info = local_routes.get(r[rid_i].strip())
                if rt_info is None:
                    continue
                raw_tid = r[tid_i].strip()
                meta = {c: (r[ci].strip() if ci < len(r) else "") for c, ci in opt_idx}
                trips_meta[raw_tid] = (rt_info[0], rt_info[1], rt_info[2], cid_sid, meta)
            raw.close()

            st = open_zip_csv(zf, nmap, "stop_times.txt")
            if st is None:
                return
            hdr, reader, raw = st
            idx = {h: i for i, h in enumerate(hdr)}
            tid_i = idx["trip_id"]
            sid_i = idx["stop_id"]
            pertinent_trips: set[str] = set()
            for r in reader:
                if r[sid_i] in swiss_raw_stop_ids and r[tid_i] in trips_meta:
                    pertinent_trips.add(r[tid_i])
            raw.close()

            if not pertinent_trips:
                self.stats["per_feed"][feed_id] = {
                    "role": "tier2",
                    "swiss_raw_stops": len(swiss_raw_stop_ids),
                    "pertinent_trips": 0,
                    "trips_emitted": 0,
                }
                return

            trip_rows_raw: dict[str, list[tuple[int, str, int | None, int | None, int, int]]] = defaultdict(list)
            used_raw_stops: set[str] = set()
            st = open_zip_csv(zf, nmap, "stop_times.txt")
            assert st is not None
            hdr, reader, raw = st
            idx = {h: i for i, h in enumerate(hdr)}
            tid_i = idx["trip_id"]
            seq_i = idx["stop_sequence"]
            sid_i = idx["stop_id"]
            arr_i = idx["arrival_time"]
            dep_i = idx["departure_time"]
            pu_i = idx.get("pickup_type", -1)
            do_i = idx.get("drop_off_type", -1)
            for r in reader:
                tid = r[tid_i]
                if tid not in pertinent_trips:
                    continue
                rsid = r[sid_i]
                if rsid not in raw_stops:
                    continue
                try:
                    seq = int(r[seq_i])
                except ValueError:
                    continue
                pu = int(r[pu_i]) if 0 <= pu_i < len(r) and r[pu_i].isdigit() else 0
                do = int(r[do_i]) if 0 <= do_i < len(r) and r[do_i].isdigit() else 0
                used_raw_stops.add(rsid)
                trip_rows_raw[tid].append((seq, rsid, parse_gtfs_time(r[arr_i]), parse_gtfs_time(r[dep_i]), pu, do))
            raw.close()

            needed_parents = {
                raw_stops[s].get("parent_station", "")
                for s in used_raw_stops
                if raw_stops[s].get("parent_station", "") in raw_stops
            }
            parent_stid_map: dict[str, int] = {}
            for pid in needed_parents:
                prow = raw_stops[pid]
                _, stid, _ = self.stop_reg.resolve_or_create_stop(
                    feed_id=feed_id,
                    raw_stop_id=pid,
                    name=prow.get("stop_name", ""),
                    lat=prow["_lat"],
                    lon=prow["_lon"],
                    platform_code=prow.get("platform_code", ""),
                    wheelchair=prow.get("wheelchair_boarding", ""),
                    raw_didok=prow.get("didok", ""),
                    raw_ifopt=prow.get("stop_ifopt", ""),
                    raw_orig_id=prow.get("original_stop_id", ""),
                    prefer_rail_radius=is_rail_feed,
                )
                parent_stid_map[pid] = stid

            resolved_stops: dict[str, tuple[int, int]] = {}
            for rsid in used_raw_stops:
                srow = raw_stops[rsid]
                pid = srow.get("parent_station", "")
                stop_id, stid, _ = self.stop_reg.resolve_or_create_stop(
                    feed_id=feed_id,
                    raw_stop_id=rsid,
                    name=srow.get("stop_name", ""),
                    lat=srow["_lat"],
                    lon=srow["_lon"],
                    platform_code=srow.get("platform_code", ""),
                    wheelchair=srow.get("wheelchair_boarding", ""),
                    raw_didok=srow.get("didok", ""),
                    raw_ifopt=srow.get("stop_ifopt", ""),
                    raw_orig_id=srow.get("original_stop_id", ""),
                    parent_station_id=parent_stid_map.get(pid),
                    prefer_rail_radius=is_rail_feed,
                )
                resolved_stops[rsid] = (stop_id, stid)

            emitted = 0
            dedup_before = self.stats["trips_deduplicated"]
            for tid, rlist in trip_rows_raw.items():
                route_id, mode, tz_off, cid_sid, meta = trips_meta[tid]
                mapped = [
                    (seq, resolved_stops[rsid][1], resolved_stops[rsid][0], a, d, pu, do)
                    for seq, rsid, a, d, pu, do in rlist
                ]
                if self._emit_trip(
                    feed_id, tid, meta, route_id, mode, cid_sid, tz_off,
                    mapped, raw_freqs.get(tid, []), is_primary=False,
                ):
                    emitted += 1

            xfers = self._ingest_transfers(feed_id, zf, nmap, service_map)
            deduped = self.stats["trips_deduplicated"] - dedup_before
            self.stats["per_feed"][feed_id] = {
                "role": "tier2",
                "swiss_raw_stops": len(swiss_raw_stop_ids),
                "pertinent_trips": len(pertinent_trips),
                "trips_emitted": emitted,
                "trips_deduplicated": deduped,
                "transfers_kept": xfers,
                "elapsed_s": round(time.time() - t0, 2),
            }
            print(
                f"  -> {feed_id:10}: {len(pertinent_trips):6,} CH-touching trips -> "
                f"{emitted:6,} emitted, {deduped:5,} deduplicated, {xfers:4,} transfers ({time.time()-t0:.1f}s)",
                flush=True,
            )

    def build_footpaths_and_write_tables(self, max_walk_m: float = 400.0, max_walk_s: int = 600) -> dict[str, int]:

        t0 = time.time()

        for stid, vals in self.intra_station_times.items():
            vals.sort()
            self.stop_reg.stations[stid]["default_min_transfer_s"] = vals[len(vals) // 2]

        footpaths: dict[tuple[int, int], tuple[int, int, str]] = {}
        for (u, v), mtt in self.explicit_station_walk.items():
            if u == v or (u, v) in self.forbidden_station_pairs:
                continue
            su = self.stop_reg.stations[u]
            sv = self.stop_reg.stations[v]
            dist = int(round(haversine_m(su["lat"], su["lon"], sv["lat"], sv["lon"])))
            footpaths[(u, v)] = (mtt, dist, "explicit_gtfs")

        synth_count = 0
        grid = self.stop_reg.grid
        stations = self.stop_reg.stations
        for st in stations:
            u = st["station_id"]

            if st["modes_mask"] == 0:
                continue
            lat_u, lon_u = st["lat"], st["lon"]
            for v in grid.query_radius(lat_u, lon_u, max_walk_m):
                if v <= u:
                    continue
                sv = stations[v]
                if sv["modes_mask"] == 0:
                    continue
                dist = haversine_m(lat_u, lon_u, sv["lat"], sv["lon"])
                if dist > max_walk_m:
                    continue

                walk_s = int(math.ceil(dist)) + 30
                if walk_s > max_walk_s:
                    continue
                dist_i = int(round(dist))
                for a, b in ((u, v), (v, u)):
                    if (a, b) in self.forbidden_station_pairs:
                        continue
                    cur = footpaths.get((a, b))
                    if cur is None or walk_s < cur[0]:
                        footpaths[(a, b)] = (walk_s, dist_i, "spatial_walk")
                        synth_count += 1

        adj: dict[int, dict[int, tuple[int, int, str]]] = defaultdict(dict)
        in_adj: dict[int, set[int]] = defaultdict(set)
        for (u, v), val in footpaths.items():
            adj[u][v] = val
            in_adj[v].add(u)

        closed_added = 0

        for _ in range(4):
            updates: list[tuple[int, int, int, int]] = []
            for mid, out_edges in list(adj.items()):
                in_nodes = in_adj.get(mid)
                if not in_nodes:
                    continue
                for u in list(in_nodes):
                    t_um, d_um, _ = adj[u][mid]
                    for w, (t_mw, d_mw, _) in out_edges.items():
                        if u == w or (u, w) in self.forbidden_station_pairs:
                            continue
                        tot_t = t_um + t_mw
                        if tot_t > max_walk_s:
                            continue
                        cur = adj[u].get(w)
                        if cur is None or tot_t < cur[0]:
                            updates.append((u, w, tot_t, d_um + d_mw))
            if not updates:
                break
            for u, w, tot_t, tot_d in updates:
                cur = adj[u].get(w)
                if cur is None or tot_t < cur[0]:
                    if cur is None:
                        closed_added += 1
                    adj[u][w] = (tot_t, tot_d, "transitive_closure")
                    in_adj[w].add(u)

        with open(self.clean_dir / "agencies.csv", "w", encoding="utf-8", newline="") as f:
            w = csv.writer(f)
            w.writerow(["agency_id", "feed_id", "raw_agency_id", "name", "timezone"])
            for a in self.agencies:
                w.writerow([a["agency_id"], a["feed_id"], a["raw_agency_id"], a["name"], a["timezone"]])

        with open(self.clean_dir / "routes.csv", "w", encoding="utf-8", newline="") as f:
            w = csv.writer(f)
            w.writerow(["route_id", "agency_id", "feed_id", "raw_route_id", "short_name", "long_name", "mode", "raw_route_type", "color"])
            for r in self.routes:
                w.writerow([
                    r["route_id"], r["agency_id"], r["feed_id"], r["raw_route_id"],
                    r["short_name"], r["long_name"], r["mode"], r["raw_route_type"], r["color"],
                ])

        with open(self.clean_dir / "line_patterns.csv", "w", encoding="utf-8", newline="") as f:
            w = csv.writer(f)
            w.writerow(["line_pattern_id", "route_id", "direction_id", "mode", "stop_count", "station_ids", "pickup_types", "drop_off_types"])
            for pid, rid, did, mode, st_ids, pus, dos in self.line_patterns:
                w.writerow([
                    pid, rid, did, mode, len(st_ids),
                    ";".join(map(str, st_ids)),
                    ";".join(map(str, pus)),
                    ";".join(map(str, dos)),
                ])

        with open(self.clean_dir / "trips.csv", "w", encoding="utf-8", newline="") as f:
            w = csv.writer(f)
            w.writerow([
                "trip_id", "route_id", "line_pattern_id", "service_id", "direction_id",
                "headsign", "short_name", "bikes_allowed", "wheelchair_accessible",
                "is_frequency_based", "feed_id", "raw_trip_id", "original_trip_id",
            ])
            for t in self.trips:
                w.writerow([
                    t["trip_id"], t["route_id"], t["line_pattern_id"], t["service_id"],
                    t["direction_id"], t["headsign"], t["short_name"], t["bikes_allowed"],
                    t["wheelchair_accessible"], t["is_frequency_based"], t["feed_id"],
                    t["raw_trip_id"], t["original_trip_id"],
                ])

        with open(self.clean_dir / "trip_source_aliases.csv", "w", encoding="utf-8", newline="") as f:
            w = csv.writer(f)
            w.writerow(["feed_id", "raw_trip_id", "canonical_trip_id"])
            for fid, rtid, ctid in self.trip_aliases:
                w.writerow([fid, rtid, ctid])

        with open(self.clean_dir / "frequencies.csv", "w", encoding="utf-8", newline="") as f:
            w = csv.writer(f)
            w.writerow(["trip_id", "start_s", "end_s", "headway_s", "exact_times"])
            for row in self.frequencies:
                w.writerow(row)

        with open(self.clean_dir / "transfers.csv", "w", encoding="utf-8", newline="") as f:
            w = csv.writer(f)
            w.writerow([
                "from_station_id", "to_station_id", "from_stop_id", "to_stop_id",
                "from_trip_id", "to_trip_id", "service_id", "transfer_type",
                "min_transfer_s", "distance_m", "source",
            ])
            for x in self.explicit_transfers:
                w.writerow([
                    x["from_station_id"], x["to_station_id"], x["from_stop_id"], x["to_stop_id"],
                    x["from_trip_id"], x["to_trip_id"], x["service_id"], x["transfer_type"],
                    x["min_transfer_s"], x["distance_m"], x["source"],
                ])

        fp_total = 0
        with open(self.clean_dir / "station_footpaths.csv", "w", encoding="utf-8", newline="") as f:
            w = csv.writer(f)
            w.writerow(["from_station_id", "to_station_id", "min_transfer_s", "distance_m", "source"])
            for u in sorted(adj.keys()):
                for v in sorted(adj[u].keys()):
                    t_s, d_m, src = adj[u][v]
                    w.writerow([u, v, t_s, d_m, src])
                    fp_total += 1

        print(
            f"[Footpaths] explicit_transfers={len(self.explicit_transfers):,}, "
            f"spatial_walk={synth_count:,}, transitive_added={closed_added:,}, "
            f"total_station_footpaths={fp_total:,} ({time.time()-t0:.1f}s)",
            flush=True,
        )
        return {
            "explicit_transfers": len(self.explicit_transfers),
            "spatial_walk_edges": synth_count,
            "transitive_closure_edges_added": closed_added,
            "total_station_footpaths": fp_total,
        }

def clean_gtfs_flex(
    zip_path: Path, clean_dir: Path, cal_reg: CalendarRegistry, stop_reg: StopRegistry
) -> dict[str, int]:

    with zipfile.ZipFile(zip_path) as zf:
        nmap = {Path(n).name: n for n in zf.namelist() if not n.endswith("/")}
        service_map = cal_reg.load_feed_services(zf, nmap)

        flex_stop_to_station: dict[str, int] = {}
        sp = open_zip_csv(zf, nmap, "stops.txt")
        if sp is not None:
            hdr, reader, raw = sp
            idx = {h: i for i, h in enumerate(hdr)}
            for r in reader:
                row = {h: (r[i].strip() if i < len(r) else "") for h, i in idx.items()}
                try:
                    lat, lon = float(row["stop_lat"]), float(row["stop_lon"])
                except (ValueError, KeyError):
                    continue
                _, stid, _ = stop_reg.resolve_or_create_stop(
                    feed_id=FLEX_GTFS_FEED,
                    raw_stop_id=row["stop_id"],
                    name=row.get("stop_name", ""),
                    lat=lat,
                    lon=lon,
                )
                stop_reg.mark_station_mode(stid, "demand_responsive")
                flex_stop_to_station[row["stop_id"]] = stid
            raw.close()

        lg_names: dict[str, str] = {}
        lg = open_zip_csv(zf, nmap, "location_groups.txt")
        if lg is not None:
            hdr, reader, raw = lg
            idx = {h: i for i, h in enumerate(hdr)}
            for r in reader:
                lg_names[r[idx["location_group_id"]].strip()] = r[idx["location_group_name"]].strip()
            raw.close()

        lg_stations: dict[str, set[int]] = defaultdict(set)
        lgs = open_zip_csv(zf, nmap, "location_group_stops.txt")
        if lgs is not None:
            hdr, reader, raw = lgs
            idx = {h: i for i, h in enumerate(hdr)}
            for r in reader:
                gid = r[idx["location_group_id"]].strip()
                sid = r[idx["stop_id"]].strip()
                if sid in flex_stop_to_station:
                    lg_stations[gid].add(flex_stop_to_station[sid])
            raw.close()

        booking_rules: dict[str, dict[str, str]] = {}
        br = open_zip_csv(zf, nmap, "booking_rules.txt")
        if br is not None:
            hdr, reader, raw = br
            idx = {h: i for i, h in enumerate(hdr)}
            for r in reader:
                row = {h: (r[i].strip() if i < len(r) else "") for h, i in idx.items()}
                booking_rules[row["booking_rule_id"]] = row
            raw.close()

        route_names: dict[str, str] = {}
        rt = open_zip_csv(zf, nmap, "routes.txt")
        if rt is not None:
            hdr, reader, raw = rt
            idx = {h: i for i, h in enumerate(hdr)}
            for r in reader:
                rid = r[idx["route_id"]].strip()
                sn = r[idx.get("route_short_name", -1)].strip() if "route_short_name" in idx else ""
                ln = r[idx.get("route_long_name", -1)].strip() if "route_long_name" in idx else ""
                route_names[rid] = sn or ln or rid
            raw.close()

        trip_info: dict[str, tuple[str, int]] = {}
        tr = open_zip_csv(zf, nmap, "trips.txt")
        if tr is not None:
            hdr, reader, raw = tr
            idx = {h: i for i, h in enumerate(hdr)}
            for r in reader:
                cid_sid = service_map.get(r[idx["service_id"]].strip())
                if cid_sid is not None:
                    trip_info[r[idx["trip_id"]].strip()] = (r[idx["route_id"]].strip(), cid_sid)
            raw.close()

        geojson_doc = {"type": "FeatureCollection", "features": []}
        poly_names: dict[str, str] = {}
        if "locations.geojson" in nmap:
            with zf.open(nmap["locations.geojson"]) as f:
                raw_geo = json.loads(f.read().decode("utf-8-sig"))
                for ft in raw_geo.get("features", []):
                    fid = str(ft.get("id", ""))
                    props = ft.get("properties") or {}
                    poly_names[fid] = props.get("stop_name") or fid
                    geojson_doc["features"].append({
                        "type": "Feature",
                        "id": fid,
                        "properties": {
                            "location_id": fid,
                            "name": props.get("stop_name", ""),
                            "description": props.get("stop_desc", ""),
                        },
                        "geometry": ft.get("geometry"),
                    })

        flex_windows: list[dict[str, Any]] = []
        seen_windows: set[tuple] = set()
        st = open_zip_csv(zf, nmap, "stop_times.txt")
        if st is not None:
            hdr, reader, raw = st
            idx = {h: i for i, h in enumerate(hdr)}
            for r in reader:
                row = {h: (r[i].strip() if i < len(r) else "") for h, i in idx.items()}
                tid = row.get("trip_id", "")
                if tid not in trip_info:
                    continue
                rid, cid_sid = trip_info[tid]
                start_s = parse_gtfs_time(row.get("start_pickup_drop_off_window", ""))
                end_s = parse_gtfs_time(row.get("end_pickup_drop_off_window", ""))
                if start_s is None or end_s is None:
                    continue
                lg_id = row.get("location_group_id", "")
                loc_id = row.get("location_id", "")
                zone_type = "stop_group" if lg_id else ("polygon" if loc_id else "stop")
                zone_key = lg_id or loc_id or row.get("stop_id", "")
                if not zone_key:
                    continue
                br_id = row.get("pickup_booking_rule_id") or row.get("drop_off_booking_rule_id") or ""
                rule = booking_rules.get(br_id, {})
                sig = (rid, cid_sid, zone_type, zone_key, start_s, end_s, br_id)
                if sig in seen_windows:
                    continue
                seen_windows.add(sig)
                name = lg_names.get(lg_id) or poly_names.get(loc_id) or route_names.get(rid, zone_key)

                def mins_to_s(v: str) -> str:
                    try:
                        return str(int(v) * 60) if v else ""
                    except ValueError:
                        return ""
                flex_windows.append({
                    "flex_zone_id": len(flex_windows),
                    "feed_id": FLEX_GTFS_FEED,
                    "raw_route_id": rid,
                    "route_name": route_names.get(rid, ""),
                    "service_id": cid_sid,
                    "zone_type": zone_type,
                    "zone_key": zone_key,
                    "name": name,
                    "start_window_s": start_s,
                    "end_window_s": end_s,
                    "prior_notice_min_s": mins_to_s(rule.get("prior_notice_duration_min", "")),
                    "prior_notice_max_s": mins_to_s(rule.get("prior_notice_duration_max", "")),
                    "booking_type": rule.get("booking_type", ""),
                    "booking_url": rule.get("booking_url", ""),
                    "phone_number": rule.get("phone_number", ""),
                })
            raw.close()

    with open(clean_dir / "flex_zones.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow([
            "flex_zone_id", "feed_id", "raw_route_id", "route_name", "service_id",
            "zone_type", "zone_key", "name", "start_window_s", "end_window_s",
            "prior_notice_min_s", "prior_notice_max_s", "booking_type", "booking_url", "phone_number",
        ])
        for fw in flex_windows:
            w.writerow([
                fw["flex_zone_id"], fw["feed_id"], fw["raw_route_id"], fw["route_name"],
                fw["service_id"], fw["zone_type"], fw["zone_key"], fw["name"],
                fw["start_window_s"], fw["end_window_s"], fw["prior_notice_min_s"],
                fw["prior_notice_max_s"], fw["booking_type"], fw["booking_url"], fw["phone_number"],
            ])

    links_written = 0
    with open(clean_dir / "flex_zone_stations.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["flex_zone_id", "zone_key", "station_id"])
        for fw in flex_windows:
            if fw["zone_type"] == "stop_group":
                for stid in sorted(lg_stations.get(fw["zone_key"], set())):
                    w.writerow([fw["flex_zone_id"], fw["zone_key"], stid])
                    links_written += 1

    with open(clean_dir / "flex_zones.geojson", "w", encoding="utf-8") as f:
        json.dump(geojson_doc, f, ensure_ascii=False)

    print(
        f"[GTFS-Flex] {len(flex_windows)} flex service windows, "
        f"{links_written} zone->station links, {len(geojson_doc['features'])} polygons",
        flush=True,
    )
    return {
        "flex_windows": len(flex_windows),
        "flex_zone_station_links": links_written,
        "flex_polygons": len(geojson_doc["features"]),
    }

def pick_localized_text(val: Any) -> str:

    if isinstance(val, str):
        return val.strip()
    if isinstance(val, list):
        pref = ("de", "fr", "it", "en")
        by_lang = {}
        first = ""
        for item in val:
            if isinstance(item, dict) and item.get("text"):
                txt = str(item["text"]).strip()
                if not first:
                    first = txt
                lang = str(item.get("language", "")).lower()[:2]
                by_lang[lang] = txt
        for p in pref:
            if p in by_lang:
                return by_lang[p]
        return first
    return ""

def in_gbfs_bbox(lat: float, lon: float) -> bool:
    return GBFS_BBOX[0] <= lat <= GBFS_BBOX[1] and GBFS_BBOX[2] <= lon <= GBFS_BBOX[3]

def clean_gbfs(raw_gbfs_dir: Path, clean_dir: Path) -> dict[str, int]:

    stations_out: list[list[Any]] = []
    vehicles_out: list[list[Any]] = []
    geofence_features: list[dict[str, Any]] = []
    feeds_processed = 0
    out_of_bbox_dropped = 0

    for folder in sorted(raw_gbfs_dir.iterdir()):
        if not folder.is_dir():
            continue
        disc = folder / "gbfs.json"
        if not disc.exists():
            continue
        fid = folder.name
        is_aggregator = fid == "gbfs-sharedmobility.ch"
        feeds_processed += 1

        vt_map: dict[str, tuple[str, str, str]] = {}
        vt_file = folder / "vehicle_types.json"
        if vt_file.exists():
            try:
                vdoc = json.loads(vt_file.read_text(encoding="utf-8"))
                for vt in vdoc.get("data", {}).get("vehicle_types", []):
                    vtid = str(vt.get("vehicle_type_id", ""))
                    if vtid:
                        vt_map[vtid] = (
                            str(vt.get("form_factor", "")).lower(),
                            str(vt.get("propulsion_type", "")).lower(),
                            str(vt.get("max_range_meters", "")),
                        )
            except Exception:
                pass

        agg_provider_type: dict[str, str] = {}
        if is_aggregator and (folder / "providers.json").exists():
            pdoc = json.loads((folder / "providers.json").read_text(encoding="utf-8"))
            for p in pdoc.get("data", {}).get("providers", []):
                pid = str(p.get("provider_id", ""))
                agg_provider_type[pid] = str(p.get("vehicle_type", "")).lower()

        st_status: dict[str, dict[str, Any]] = {}
        ss_file = folder / "station_status.json"
        if ss_file.exists():
            try:
                sdoc = json.loads(ss_file.read_text(encoding="utf-8"))
                for s in sdoc.get("data", {}).get("stations", []):
                    sid = str(s.get("station_id", ""))
                    if sid:
                        st_status[sid] = s
            except Exception:
                pass

        si_file = folder / "station_information.json"
        if si_file.exists():
            try:
                idoc = json.loads(si_file.read_text(encoding="utf-8"))
                for s in idoc.get("data", {}).get("stations", []):
                    prov = str(s.get("provider_id", "")) if is_aggregator else fid
                    if is_aggregator and prov not in SHAREDMOBILITY_FALLBACK_PROVIDERS:
                        continue
                    try:
                        lat = float(s["lat"])
                        lon = float(s["lon"])
                    except (KeyError, TypeError, ValueError):
                        continue
                    if not in_gbfs_bbox(lat, lon):
                        out_of_bbox_dropped += 1
                        continue
                    sid = str(s.get("station_id", ""))
                    st = st_status.get(sid, {})
                    veh_avail = st.get("num_vehicles_available")
                    if veh_avail is None:
                        veh_avail = st.get("num_bikes_available", "")
                    docks_avail = st.get("num_docks_available", "")
                    is_renting = 1 if st.get("is_renting", True) else 0
                    is_returning = 1 if st.get("is_returning", True) else 0
                    is_installed = 1 if st.get("is_installed", True) else 0
                    if not is_installed:
                        continue

                    ffs = set()
                    for vta in st.get("vehicle_types_available", []) or []:
                        vtid = str(vta.get("vehicle_type_id", ""))
                        if vtid in vt_map and vt_map[vtid][0]:
                            ffs.add(vt_map[vtid][0])
                    if not ffs and is_aggregator and prov in agg_provider_type:
                        ffs.add(agg_provider_type[prov])
                    elif not ffs and vt_map:
                        ffs = {v[0] for v in vt_map.values() if v[0]}
                    stations_out.append([
                        fid, prov, sid, pick_localized_text(s.get("name", "")),
                        f"{lat:.7f}", f"{lon:.7f}",
                        s.get("capacity", ""),
                        veh_avail, docks_avail,
                        is_renting, is_returning,
                        1 if s.get("is_virtual_station") else 0,
                        "|".join(sorted(ffs)),
                        st.get("last_reported", ""),
                    ])
            except Exception:
                pass

        for vfname, list_key, id_key in (
            ("vehicle_status.json", "vehicles", "vehicle_id"),
            ("free_bike_status.json", "bikes", "bike_id"),
        ):
            vf = folder / vfname
            if not vf.exists():
                continue
            try:
                vdoc = json.loads(vf.read_text(encoding="utf-8"))
                for v in vdoc.get("data", {}).get(list_key, []):
                    prov = str(v.get("provider_id", "")) if is_aggregator else fid
                    if is_aggregator and prov not in SHAREDMOBILITY_FALLBACK_PROVIDERS:
                        continue
                    if v.get("is_reserved") or v.get("is_disabled"):
                        continue
                    try:
                        lat = float(v["lat"])
                        lon = float(v["lon"])
                    except (KeyError, TypeError, ValueError):
                        continue
                    if not in_gbfs_bbox(lat, lon):
                        out_of_bbox_dropped += 1
                        continue
                    vtid = str(v.get("vehicle_type_id", ""))
                    ff, prop, max_r = vt_map.get(vtid, ("", "", ""))
                    if not ff:
                        ff = str(v.get("vehicle_type", "")).lower() or agg_provider_type.get(prov, "")
                    rng = v.get("current_range_meters")
                    if rng is None:
                        rng = max_r
                    vehicles_out.append([
                        fid, prov, str(v.get(id_key, "")),
                        f"{lat:.7f}", f"{lon:.7f}",
                        ff, prop, rng,
                        v.get("station_id", ""),
                        v.get("last_reported", ""),
                    ])
            except Exception:
                pass

        gf = folder / "geofencing_zones.json"
        if gf.exists():
            try:
                gdoc = json.loads(gf.read_text(encoding="utf-8"))
                feats = gdoc.get("data", {}).get("geofencing_zones", {}).get("features", [])
                for idx_f, ft in enumerate(feats):
                    props = ft.get("properties") or {}
                    prov = str(props.get("provider_id", "")) if is_aggregator else fid
                    if is_aggregator and prov not in SHAREDMOBILITY_FALLBACK_PROVIDERS:
                        continue
                    rules = props.get("rules") or []

                    norm_rules = []
                    for rl in rules:
                        norm_rules.append({
                            "ride_start_allowed": rl.get("ride_start_allowed", rl.get("ride_allowed", True)),
                            "ride_end_allowed": rl.get("ride_end_allowed", rl.get("ride_allowed", True)),
                            "ride_through_allowed": rl.get("ride_through_allowed", True),
                            "station_parking": rl.get("station_parking", False),
                            "maximum_speed_kph": rl.get("maximum_speed_kph"),
                        })
                    geofence_features.append({
                        "type": "Feature",
                        "properties": {
                            "system_id": fid,
                            "provider_id": prov,
                            "zone_index": idx_f,
                            "name": pick_localized_text(props.get("name", "")),
                            "rules": norm_rules,
                        },
                        "geometry": ft.get("geometry"),
                    })
            except Exception:
                pass

    with open(clean_dir / "shared_mobility_stations.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow([
            "system_id", "provider_id", "raw_station_id", "name", "lat", "lon",
            "capacity", "vehicles_available", "docks_available",
            "is_renting", "is_returning", "is_virtual", "form_factors", "last_reported",
        ])
        w.writerows(stations_out)

    with open(clean_dir / "shared_mobility_vehicles.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow([
            "system_id", "provider_id", "raw_vehicle_id", "lat", "lon",
            "form_factor", "propulsion_type", "range_m", "raw_station_id", "last_reported",
        ])
        w.writerows(vehicles_out)

    with open(clean_dir / "shared_mobility_geofences.geojson", "w", encoding="utf-8") as f:
        json.dump({"type": "FeatureCollection", "features": geofence_features}, f, ensure_ascii=False)

    print(
        f"[GBFS] {feeds_processed} feeds -> {len(stations_out):,} stations, "
        f"{len(vehicles_out):,} available free vehicles, {len(geofence_features):,} geofences "
        f"({out_of_bbox_dropped} out-of-bbox dropped)",
        flush=True,
    )
    return {
        "gbfs_feeds_processed": feeds_processed,
        "shared_mobility_stations": len(stations_out),
        "shared_mobility_vehicles": len(vehicles_out),
        "shared_mobility_geofences": len(geofence_features),
        "out_of_bbox_dropped": out_of_bbox_dropped,
    }

def _read_varint(buf: bytes, pos: int) -> tuple[int, int]:
    val = 0
    shift = 0
    while pos < len(buf):
        b = buf[pos]
        pos += 1
        val |= (b & 0x7F) << shift
        if not (b & 0x80):
            return val, pos
        shift += 7
    return val, pos

def _to_signed_int32(v: int) -> int:
    v &= 0xFFFFFFFF
    return v - 0x100000000 if v >= 0x80000000 else v

def _iter_proto(buf: bytes):
    pos = 0
    n = len(buf)
    while pos < n:
        tag, pos = _read_varint(buf, pos)
        fnum = tag >> 3
        wtype = tag & 7
        if wtype == 0:
            v, pos = _read_varint(buf, pos)
            yield fnum, wtype, v
        elif wtype == 1:
            v = buf[pos : pos + 8]
            pos += 8
            yield fnum, wtype, v
        elif wtype == 2:
            ln, pos = _read_varint(buf, pos)
            v = buf[pos : pos + ln]
            pos += ln
            yield fnum, wtype, v
        elif wtype == 5:
            v = buf[pos : pos + 4]
            pos += 4
            yield fnum, wtype, v
        else:
            break

def _decode_str(b: bytes) -> str:
    return b.decode("utf-8", errors="replace")

def _parse_trip_descriptor(buf: bytes) -> dict[str, Any]:
    d: dict[str, Any] = {}
    for fn, wt, val in _iter_proto(buf):
        if fn == 1 and wt == 2:
            d["trip_id"] = _decode_str(val)
        elif fn == 2 and wt == 2:
            d["start_time"] = _decode_str(val)
        elif fn == 3 and wt == 2:
            d["start_date"] = _decode_str(val)
        elif fn == 4 and wt == 0:
            d["schedule_relationship"] = val
        elif fn == 5 and wt == 2:
            d["route_id"] = _decode_str(val)
        elif fn == 6 and wt == 0:
            d["direction_id"] = val
    return d

def _parse_stop_time_event(buf: bytes) -> tuple[int | None, int | None]:
    delay = None
    epoch_t = None
    for fn, wt, val in _iter_proto(buf):
        if fn == 1 and wt == 0:
            delay = _to_signed_int32(val)
        elif fn == 2 and wt == 0:
            epoch_t = val
    return delay, epoch_t

def _parse_translated_string(buf: bytes) -> str:
    texts = []
    for fn, wt, val in _iter_proto(buf):
        if fn == 1 and wt == 2:
            for sfn, swt, sval in _iter_proto(val):
                if sfn == 1 and swt == 2:
                    texts.append(_decode_str(sval).replace("\n", " ").strip())
    return " | ".join(t for t in texts if t)

def clean_gtfs_rt(
    raw_rt_dir: Path,
    catalog: list[dict[str, Any]],
    clean_dir: Path,
    cleaner: TimetableCleaner,
    stop_reg: StopRegistry,
) -> dict[str, int]:

    cat_by_id = {c["id"]: c for c in catalog}
    tu_rows: list[list[Any]] = []
    alert_rows: list[list[Any]] = []
    total_entities = 0
    matched_tu = 0
    matched_alerts = 0

    for pb_path in sorted(raw_rt_dir.glob("*.pb")):
        fid = pb_path.stem
        meta = cat_by_id.get(fid, {})
        static_refs = [s.strip() for s in (meta.get("static_reference") or "").split("|") if s.strip()]
        data = pb_path.read_bytes()
        if not data or data[:1] in (b"<", b"{"):
            continue

        header_ts = 0
        for fn, wt, val in _iter_proto(data):
            if fn == 1 and wt == 2:
                for hfn, hwt, hval in _iter_proto(val):
                    if hfn == 3 and hwt == 0:
                        header_ts = hval
            elif fn == 2 and wt == 2:
                total_entities += 1
                ent_id = ""
                tu_buf = None
                alert_buf = None
                for efn, ewt, eval_ in _iter_proto(val):
                    if efn == 1 and ewt == 2:
                        ent_id = _decode_str(eval_)
                    elif efn == 3 and ewt == 2:
                        tu_buf = eval_
                    elif efn == 5 and ewt == 2:
                        alert_buf = eval_

                if tu_buf is not None:
                    td: dict[str, Any] = {}
                    stus: list[bytes] = []
                    tu_delay = None
                    for tfn, twt, tval in _iter_proto(tu_buf):
                        if tfn == 1 and twt == 2:
                            td = _parse_trip_descriptor(tval)
                        elif tfn == 2 and twt == 2:
                            stus.append(tval)
                        elif tfn == 5 and twt == 0:
                            tu_delay = _to_signed_int32(tval)

                    raw_tid = td.get("trip_id", "")
                    canon_tid = -1
                    matched_ref = ""
                    for sref in static_refs:
                        c = cleaner.trip_id_map.get((sref, raw_tid))
                        if c is not None:
                            canon_tid = c
                            matched_ref = sref
                            break
                    if canon_tid < 0:
                        continue
                    matched_tu += 1
                    if not stus:
                        tu_rows.append([
                            fid, matched_ref, header_ts, canon_tid, raw_tid,
                            td.get("start_date", ""), td.get("schedule_relationship", 0),
                            "", "", "", tu_delay if tu_delay is not None else "",
                            tu_delay if tu_delay is not None else "", "", "", "",
                        ])
                    for stu in stus:
                        seq = ""
                        raw_sid = ""
                        srel = 0
                        arr_d, arr_t = None, None
                        dep_d, dep_t = None, None
                        for sfn, swt, sval in _iter_proto(stu):
                            if sfn == 1 and swt == 0:
                                seq = sval
                            elif sfn == 2 and swt == 2:
                                arr_d, arr_t = _parse_stop_time_event(sval)
                            elif sfn == 3 and swt == 2:
                                dep_d, dep_t = _parse_stop_time_event(sval)
                            elif sfn == 4 and swt == 2:
                                raw_sid = _decode_str(sval)
                            elif sfn == 5 and swt == 0:
                                srel = sval
                        s_entry = stop_reg.source_map.get((matched_ref, raw_sid)) if raw_sid else None
                        stop_id = s_entry[0] if s_entry else ""
                        station_id = s_entry[1] if s_entry else ""
                        tu_rows.append([
                            fid, matched_ref, header_ts, canon_tid, raw_tid,
                            td.get("start_date", ""), td.get("schedule_relationship", 0),
                            seq, stop_id, station_id,
                            arr_d if arr_d is not None else "",
                            dep_d if dep_d is not None else "",
                            arr_t if arr_t is not None else "",
                            dep_t if dep_t is not None else "",
                            srel,
                        ])

                if alert_buf is not None:
                    active_start, active_end = "", ""
                    cause, effect = "", ""
                    header_txt, desc_txt = "", ""
                    aff_routes, aff_stops, aff_trips = set(), set(), set()
                    for afn, awt, aval in _iter_proto(alert_buf):
                        if afn == 1 and awt == 2 and not active_start:
                            for pfn, pwt, pval in _iter_proto(aval):
                                if pfn == 1 and pwt == 0:
                                    active_start = pval
                                elif pfn == 2 and pwt == 0:
                                    active_end = pval
                        elif afn == 5 and awt == 2:
                            for ifn, iwt, ival in _iter_proto(aval):
                                if ifn == 2 and iwt == 2:
                                    rr = _decode_str(ival)
                                    for sref in static_refs:
                                        cr = cleaner.route_map.get((sref, rr))
                                        if cr is not None:
                                            aff_routes.add(str(cr))
                                elif ifn == 4 and iwt == 2:
                                    atd = _parse_trip_descriptor(ival)
                                    rt_id = atd.get("trip_id", "")
                                    for sref in static_refs:
                                        ct = cleaner.trip_id_map.get((sref, rt_id))
                                        if ct is not None:
                                            aff_trips.add(str(ct))
                                elif ifn == 5 and iwt == 2:
                                    rs = _decode_str(ival)
                                    for sref in static_refs:
                                        cs = stop_reg.source_map.get((sref, rs))
                                        if cs is not None:
                                            aff_stops.add(str(cs[1]))
                        elif afn == 6 and awt == 0:
                            cause = aval
                        elif afn == 7 and awt == 0:
                            effect = aval
                        elif afn == 10 and awt == 2:
                            header_txt = _parse_translated_string(aval)
                        elif afn == 11 and awt == 2:
                            desc_txt = _parse_translated_string(aval)

                    if aff_routes or aff_stops or aff_trips:
                        matched_alerts += 1
                        alert_rows.append([
                            fid, header_ts, ent_id, active_start, active_end,
                            cause, effect,
                            ";".join(sorted(aff_routes)),
                            ";".join(sorted(aff_stops)),
                            ";".join(sorted(aff_trips)),
                            header_txt, desc_txt,
                        ])

    with open(clean_dir / "rt_trip_updates.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow([
            "rt_feed_id", "static_feed_id", "header_timestamp", "trip_id", "raw_trip_id",
            "start_date", "trip_schedule_rel", "stop_seq", "stop_id", "station_id",
            "arrival_delay_s", "departure_delay_s", "arrival_epoch_s", "departure_epoch_s",
            "stop_schedule_rel",
        ])
        w.writerows(tu_rows)

    with open(clean_dir / "rt_alerts.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow([
            "rt_feed_id", "header_timestamp", "alert_id", "active_start_epoch",
            "active_end_epoch", "cause", "effect",
            "affected_route_ids", "affected_station_ids", "affected_trip_ids",
            "header_text", "description_text",
        ])
        w.writerows(alert_rows)

    print(
        f"[GTFS-RT] scanned {total_entities:,} entities -> "
        f"{matched_tu:,} matched trip updates ({len(tu_rows):,} stop-time updates), "
        f"{matched_alerts:,} matched alerts",
        flush=True,
    )
    return {
        "rt_entities_scanned": total_entities,
        "rt_matched_trips": matched_tu,
        "rt_stop_time_updates": len(tu_rows),
        "rt_matched_alerts": matched_alerts,
    }

def main() -> None:
    parser = argparse.ArgumentParser(
        description="Clean and unify Switzerland Mobility Database datasets for Transfer Pattern geo-routing."
    )
    parser.add_argument("--raw-dir", type=Path, default=Path("./datasets/raw"))
    parser.add_argument("--clean-dir", type=Path, default=Path("./datasets/clean"))
    parser.add_argument("--horizon-start", default="2026-12-13", help="Service calendar epoch start (YYYY-MM-DD)")
    parser.add_argument("--horizon-end", default="2027-12-31", help="Service calendar horizon end (YYYY-MM-DD)")
    parser.add_argument("--max-walk-m", type=float, default=400.0, help="Max footpath synthesis radius in meters")
    parser.add_argument("--max-walk-s", type=int, default=600, help="Max footpath duration (and transitive closure cap) in seconds")
    args = parser.parse_args()

    t_start = time.time()
    raw_dir: Path = args.raw_dir
    clean_dir: Path = args.clean_dir
    clean_dir.mkdir(parents=True, exist_ok=True)

    h_start = dt.date.fromisoformat(args.horizon_start)
    h_end = dt.date.fromisoformat(args.horizon_end)
    catalog = json.loads((raw_dir / "catalog.json").read_text(encoding="utf-8"))

    cal_reg = CalendarRegistry(h_start, h_end)
    stop_reg = StopRegistry()
    cleaner = TimetableCleaner(clean_dir, cal_reg, stop_reg, ref_date=h_start)

    try:

        cleaner.ingest_primary(raw_dir / "gtfs" / f"{PRIMARY_GTFS_FEED}.zip")

        print(f"[GTFS Tier-2] Ingesting {len(TIER2_GTFS_FEEDS)} active cross-border feeds...", flush=True)
        for fid in TIER2_GTFS_FEEDS:
            zp = raw_dir / "gtfs" / f"{fid}.zip"
            if zp.exists():
                cleaner.ingest_tier2_feed(fid, zp)

        flex_stats = clean_gtfs_flex(raw_dir / "gtfs" / f"{FLEX_GTFS_FEED}.zip", clean_dir, cal_reg, stop_reg)
    finally:
        cleaner.close()

    fp_stats = cleaner.build_footpaths_and_write_tables(max_walk_m=args.max_walk_m, max_walk_s=args.max_walk_s)
    stop_reg.write_csvs(clean_dir)
    cal_reg.write_csv(clean_dir / "services.csv")

    gbfs_stats = clean_gbfs(raw_dir / "gbfs", clean_dir)

    rt_stats = clean_gtfs_rt(raw_dir / "gtfs_rt", catalog, clean_dir, cleaner, stop_reg)

    file_sizes = {
        p.name: p.stat().st_size
        for p in sorted(clean_dir.iterdir())
        if p.is_file() and p.name != "manifest.json"
    }
    manifest = {
        "generated_at_utc": dt.datetime.now(dt.timezone.utc).isoformat(),
        "elapsed_seconds": round(time.time() - t_start, 2),
        "target_timezone": "Europe/Zurich",
        "calendar_horizon": {
            "epoch_start": h_start.isoformat(),
            "horizon_end": h_end.isoformat(),
            "num_days": cal_reg.num_days,
        },
        "footpath_config": {
            "max_walk_m": args.max_walk_m,
            "max_walk_s": args.max_walk_s,
            "transit_closed": True,
        },
        "mode_bits": MODE_BITS,
        "sources": {
            "primary_gtfs": PRIMARY_GTFS_FEED,
            "flex_gtfs": FLEX_GTFS_FEED,
            "tier2_gtfs": TIER2_GTFS_FEEDS,
            "excluded_gtfs": EXCLUDED_GTFS_FEEDS,
            "sharedmobility_fallback_providers": sorted(SHAREDMOBILITY_FALLBACK_PROVIDERS),
        },
        "counts": {
            "stations": len(stop_reg.stations),
            "stations_in_switzerland": sum(1 for s in stop_reg.stations if s["in_switzerland"]),
            "stops": len(stop_reg.stops),
            "stop_match_stages": dict(stop_reg.match_counts),
            "agencies": len(cleaner.agencies),
            "routes": len(cleaner.routes),
            "services_unique_bitsets": len(cal_reg.services),
            "line_patterns": len(cleaner.line_patterns),
            "trips": len(cleaner.trips),
            "trip_aliases_deduplicated": len(cleaner.trip_aliases),
            "trips_dropped_invalid": cleaner.stats["trips_dropped_invalid"],
            "stop_times": cleaner.stats["stop_times_written"],
            "frequencies": len(cleaner.frequencies),
            **fp_stats,
            **flex_stats,
            **gbfs_stats,
            **rt_stats,
        },
        "per_feed_gtfs": cleaner.stats["per_feed"],
        "output_files_bytes": file_sizes,
    }
    with open(clean_dir / "manifest.json", "w", encoding="utf-8") as f:
        json.dump(manifest, f, indent=2, ensure_ascii=False)

    print(f"\nDone in {time.time()-t_start:.1f}s! Clean datasets written to {clean_dir}", flush=True)

if __name__ == "__main__":
    main()
