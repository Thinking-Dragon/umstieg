from __future__ import annotations

import datetime
import json
import os
import shutil
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path


def run_cmd(args: list[str], cwd: Path | None = None) -> None:
    print(f"+ {' '.join(args)}", flush=True)
    res = subprocess.run(args, cwd=cwd, check=False)
    if res.returncode != 0:
        raise RuntimeError(f"command failed ({res.returncode}): {' '.join(args)}")


def atomic_symlink(target: Path, link_path: Path) -> None:
    tmp_link = link_path.with_name(f".{link_path.name}.tmp.{os.getpid()}")
    if tmp_link.exists() or tmp_link.is_symlink():
        tmp_link.unlink()
    os.symlink(str(target), str(tmp_link))
    os.replace(str(tmp_link), str(link_path))


def prune_old_releases(releases_dir: Path, keep: int, active_name: str) -> None:
    if not releases_dir.exists():
        return
    entries = sorted(
        [p for p in releases_dir.iterdir() if p.is_dir() and p.name != active_name],
        key=lambda p: p.stat().st_mtime,
        reverse=True,
    )
    for stale in entries[max(keep - 1, 0) :]:
        print(f"pruning old release: {stale}", flush=True)
        shutil.rmtree(stale, ignore_errors=True)


def trigger_reload(
    backend_url: str,
    version: str,
    clean_dir: Path,
    snapshot_dir: Path,
    hubs: int,
) -> None:
    payload = json.dumps(
        {
            "datasetVersion": version,
            "cleanDir": str(clean_dir),
            "snapshotDir": str(snapshot_dir),
            "hubs": hubs,
        }
    ).encode("utf-8")
    req = urllib.request.Request(
        f"{backend_url.rstrip('/')}/api/v1/cluster/dataset/reload",
        data=payload,
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=180) as resp:
            body = resp.read().decode("utf-8", errors="replace")
            print(f"reload response ({resp.status}): {body}", flush=True)
    except (urllib.error.URLError, OSError) as exc:
        print(f"reload skipped (backend not yet ready, pods will pick up current symlink): {exc}", flush=True)


def extract_osm_assets(
    regions: list[dict],
    extract_places_bin: str,
    extract_walk_bin: str,
    extract_gates_bin: str,
    build_shapes_bin: str,
    scripts_dir: Path,
    airports_file: Path,
    raw_dir: Path,
    clean_dir: Path,
    release_dir: Path,
    tmp_dir: Path,
    skip_fetch: bool,
    skip_places: bool,
    skip_walk: bool,
) -> None:
    has_places_bin = not skip_places and Path(extract_places_bin).exists()
    has_walk_bin = not skip_walk and Path(extract_walk_bin).exists()
    has_gates_bin = Path(extract_gates_bin).exists() and airports_file.exists()
    has_shapes_bin = Path(build_shapes_bin).exists()
    if not has_places_bin and not has_walk_bin and not has_gates_bin and not has_shapes_bin:
        return
    places_csv = clean_dir / "places.csv"
    if has_places_bin and places_csv.exists():
        places_csv.unlink()
    tmp_dir.mkdir(parents=True, exist_ok=True)
    appended = False
    walk_chunks: list[Path] = []
    downloaded_pbfs: dict[str, Path] = {}
    used_pbfs: list[Path] = []
    try:
        for reg in regions:
            osm_cfg = reg.get("osm")
            if not osm_cfg:
                continue
            osm_list = osm_cfg if isinstance(osm_cfg, list) else [osm_cfg]
            region_id = reg["id"]
            for idx, osm in enumerate(osm_list):
                filename = osm["filename"]
                url = osm["url"]
                bbox = osm.get("bbox") or reg["bbox"]
                min_lat, max_lat, min_lon, max_lon = bbox
                cached = raw_dir / "osm" / filename
                pbf_path = cached
                if not cached.exists():
                    if filename in downloaded_pbfs:
                        pbf_path = downloaded_pbfs[filename]
                    elif skip_fetch:
                        print(f"[OSM] {cached} missing and UMSTIEG_SKIP_FETCH set, skipping {region_id}", flush=True)
                        continue
                    else:
                        temp_file = tmp_dir / filename
                        print(f"[OSM] Downloading {url} ...", flush=True)
                        run_cmd(["curl", "-fsSL", "--retry", "3", "-o", str(temp_file), url])
                        downloaded_pbfs[filename] = temp_file
                        pbf_path = temp_file
                if pbf_path not in used_pbfs:
                    used_pbfs.append(pbf_path)
                if has_places_bin:
                    cmd = [
                        extract_places_bin,
                        "--input",
                        str(pbf_path),
                        "--output",
                        str(places_csv),
                        "--region",
                        region_id,
                        f"--min-lat={min_lat}",
                        f"--max-lat={max_lat}",
                        f"--min-lon={min_lon}",
                        f"--max-lon={max_lon}",
                    ]
                    if appended:
                        cmd.append("--append")
                    run_cmd(cmd)
                    appended = True
                if has_walk_bin:
                    chunk_path = tmp_dir / f"walk_{region_id.lower()}_{idx}.bin"
                    run_cmd(
                        [
                            extract_walk_bin,
                            "extract",
                            "--input",
                            str(pbf_path),
                            "--output",
                            str(chunk_path),
                            f"--min-lat={min_lat}",
                            f"--max-lat={max_lat}",
                            f"--min-lon={min_lon}",
                            f"--max-lon={max_lon}",
                        ]
                    )
                    walk_chunks.append(chunk_path)

        if has_walk_bin and walk_chunks:
            out_graph = release_dir / "umstieg_walk_graph.bin"
            cmd = [extract_walk_bin, "merge", "--output", str(out_graph), "--inputs"]
            cmd.extend(str(p) for p in walk_chunks)
            run_cmd(cmd)
        if has_gates_bin and used_pbfs:
            cmd = [
                extract_gates_bin,
                "--airports",
                str(airports_file),
                "--output",
                str(clean_dir / "airport_gates.csv"),
            ]
            for pbf in used_pbfs:
                cmd.extend(["--input", str(pbf)])
            run_cmd(cmd)
        if has_shapes_bin:
            gtfs_hops_bin = tmp_dir / "gtfs_hops.bin"
            gtfs_script = scripts_dir / "extract_gtfs_shapes.py"
            if gtfs_script.exists():
                run_cmd(
                    [
                        sys.executable,
                        str(gtfs_script),
                        "--clean-dir",
                        str(clean_dir),
                        "--raw-dir",
                        str(raw_dir),
                        "--output",
                        str(gtfs_hops_bin),
                    ]
                )
            cmd = [
                build_shapes_bin,
                "--clean-dir",
                str(clean_dir),
                "--output",
                str(release_dir / "umstieg_transit_shapes.bin"),
            ]
            if gtfs_hops_bin.exists():
                cmd.extend(["--gtfs-hops", str(gtfs_hops_bin)])
            for pbf in used_pbfs:
                cmd.extend(["--pbf", str(pbf)])
            run_cmd(cmd)
    finally:
        shutil.rmtree(tmp_dir, ignore_errors=True)


def main() -> int:
    data_root = Path(os.environ.get("UMSTIEG_DATASETS_ROOT", "/data/datasets"))
    raw_dir = Path(os.environ.get("UMSTIEG_RAW_DIR", str(data_root / "raw")))
    backend_url = os.environ.get("UMSTIEG_BACKEND_URL", "http://umstieg-backend:8080")
    backend_bin = os.environ.get("UMSTIEG_BACKEND_BIN", "/usr/local/bin/umstieg-backend")
    extract_places_bin = os.environ.get("UMSTIEG_EXTRACT_PLACES_BIN", "/usr/local/bin/extract_osm_places")
    extract_walk_bin = os.environ.get("UMSTIEG_EXTRACT_WALK_BIN", "/usr/local/bin/extract_osm_walk_graph")
    extract_gates_bin = os.environ.get("UMSTIEG_EXTRACT_GATES_BIN", "/usr/local/bin/extract_osm_gates")
    build_shapes_bin = os.environ.get("UMSTIEG_BUILD_SHAPES_BIN", "/usr/local/bin/build_transit_shapes")
    regions_file = Path(os.environ.get("UMSTIEG_REGIONS_FILE", "/app/regions/regions.json"))
    tariffs_file = Path(os.environ.get("UMSTIEG_TARIFFS_FILE", "/app/regions/tariffs.json"))
    airports_file = Path(os.environ.get("UMSTIEG_AIRPORTS_FILE", "/app/regions/airports.json"))
    hubs = int(os.environ.get("UMSTIEG_HUBS", "512"))
    keep_releases = int(os.environ.get("UMSTIEG_KEEP_RELEASES", "3"))
    scripts_dir = Path(os.environ.get("UMSTIEG_SCRIPTS_DIR", "/app/scripts"))
    skip_fetch = os.environ.get("UMSTIEG_SKIP_FETCH", "").strip().lower() in ("1", "true", "yes")
    skip_places = os.environ.get("UMSTIEG_SKIP_OSM_PLACES", "").strip().lower() in ("1", "true", "yes")
    skip_walk = os.environ.get("UMSTIEG_SKIP_OSM_WALK", "").strip().lower() in ("1", "true", "yes")

    reg_doc = json.loads(regions_file.read_text(encoding="utf-8"))
    regions = reg_doc.get("regions", [])
    if not regions:
        raise RuntimeError(f"no regions configured in {regions_file}")

    version = os.environ.get(
        "UMSTIEG_RELEASE_VERSION",
        datetime.datetime.now(datetime.timezone.utc).strftime("v%Y%m%d-%H%M%S"),
    )
    epoch_start = datetime.date.today().isoformat()

    releases_dir = data_root / "releases"
    release_dir = releases_dir / version
    clean_dir = release_dir / "clean"
    release_dir.mkdir(parents=True, exist_ok=True)

    fetch_cmd = os.environ.get("UMSTIEG_FETCH_CMD", "").strip()
    if fetch_cmd:
        run_cmd(["/bin/sh", "-c", fetch_cmd])
    elif not skip_fetch:
        run_cmd(
            [
                sys.executable,
                str(scripts_dir / "fetch_datasets.py"),
                "--raw-dir",
                str(raw_dir),
                "--regions-file",
                str(regions_file),
            ]
        )

    cleaned_region_dirs: list[Path] = []
    for reg in regions:
        rid = reg["id"]
        reg_raw_dir = raw_dir / "regions" / rid
        if not (reg_raw_dir / "gtfs").exists():
            continue
        reg_clean_dir = release_dir / f"clean_{rid.lower()}"
        run_cmd(
            [
                sys.executable,
                str(scripts_dir / "clean_region.py"),
                "--region-id",
                rid,
                "--regions-file",
                str(regions_file),
                "--raw-dir",
                str(reg_raw_dir),
                "--out-dir",
                str(reg_clean_dir),
                "--epoch-start",
                epoch_start,
            ]
        )
        cleaned_region_dirs.append(reg_clean_dir)

    if not cleaned_region_dirs:
        raise RuntimeError("no regional GTFS datasets were found to clean")

    if len(cleaned_region_dirs) == 1:
        os.replace(cleaned_region_dirs[0], clean_dir)
    else:
        cmd = [sys.executable, str(scripts_dir / "merge_clean_regions.py"), "--out-dir", str(clean_dir), "--inputs"]
        cmd.extend(str(p) for p in cleaned_region_dirs)
        run_cmd(cmd)
        for p in cleaned_region_dirs:
            shutil.rmtree(p, ignore_errors=True)

    shutil.copy2(regions_file, clean_dir / "regions.json")
    if tariffs_file.exists():
        shutil.copy2(tariffs_file, clean_dir / "tariffs.json")
    if airports_file.exists():
        shutil.copy2(airports_file, clean_dir / "airports.json")

    extract_osm_assets(
        regions,
        extract_places_bin,
        extract_walk_bin,
        extract_gates_bin,
        build_shapes_bin,
        scripts_dir,
        airports_file,
        raw_dir,
        clean_dir,
        release_dir,
        release_dir / "osm_tmp",
        skip_fetch,
        skip_places,
        skip_walk,
    )

    run_cmd(
        [
            backend_bin,
            "--clean-dir",
            str(clean_dir),
            "--snapshot-dir",
            str(release_dir),
            "--hubs",
            str(hubs),
            "--build-snapshot-only",
        ]
    )

    current_link = data_root / "current"
    atomic_symlink(release_dir, current_link)
    prune_old_releases(releases_dir, keep_releases, release_dir.name)
    trigger_reload(backend_url, version, clean_dir, release_dir, hubs)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
