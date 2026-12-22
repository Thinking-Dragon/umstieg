from __future__ import annotations

import argparse
import csv
import json
from collections import Counter
from pathlib import Path

def main() -> None:
    parser = argparse.ArgumentParser(description="Build compact location index for the Umstieg Angular app.")
    parser.add_argument("--clean-dir", type=Path, default=Path("./datasets/clean"))
    parser.add_argument("--out", type=Path, default=Path("./web/public/data/locations.json"))
    args = parser.parse_args()

    degree: Counter[int] = Counter()
    lp_path = args.clean_dir / "line_patterns.csv"
    if lp_path.exists():
        with open(lp_path, encoding="utf-8", newline="") as f:
            r = csv.DictReader(f)
            for row in r:
                sids = row.get("station_ids", "")
                if not sids:
                    continue
                for tok in sids.split(";"):
                    if tok:
                        degree[int(tok)] += 1

    stations = []
    with open(args.clean_dir / "stations.csv", encoding="utf-8", newline="") as f:
        r = csv.DictReader(f)
        for row in r:
            sid = int(row["station_id"])
            name = row["name"].strip()
            if not name:
                continue
            lat = round(float(row["lat"]), 5)
            lon = round(float(row["lon"]), 5)
            modes_mask = int(row["modes_mask"])
            in_ch = int(row["in_switzerland"])
            didok = row["didok"].strip()
            rank = degree.get(sid, 0)
            stations.append([sid, name, lat, lon, modes_mask, in_ch, didok, rank])

    def sort_key(item: list) -> tuple:
        _, name, _, _, modes_mask, in_ch, _, rank = item
        has_rail = 1 if (modes_mask & 0b11111) else 0
        return (-in_ch, -(rank * (3 if has_rail else 1)), -rank, name)

    stations.sort(key=sort_key)

    args.out.parent.mkdir(parents=True, exist_ok=True)
    payload = {
        "version": 1,
        "count": len(stations),
        "fields": ["id", "name", "lat", "lon", "modesMask", "inCh", "didok", "rank"],
        "stations": stations,
    }
    args.out.write_text(json.dumps(payload, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
    size_kb = args.out.stat().st_size / 1024.0
    print(f"Wrote {len(stations):,} stations to {args.out} ({size_kb:.1f} KB)")
    print("Top 10 hubs:", [(s[1], s[6], s[7]) for s in stations[:10]])

if __name__ == "__main__":
    main()
