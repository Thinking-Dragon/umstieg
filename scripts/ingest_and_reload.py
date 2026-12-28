import datetime
import json
import os
import shutil
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path


def run_cmd(cmd: list[str], cwd: Path | None = None) -> None:
    res = subprocess.run(cmd, cwd=str(cwd) if cwd else None, check=False)
    if res.returncode != 0:
        raise RuntimeError(f"command failed ({res.returncode}): {' '.join(cmd)}")


def atomic_symlink(target: Path, link_path: Path) -> None:
    tmp_link = link_path.with_name(f".{link_path.name}.tmp.{os.getpid()}")
    if tmp_link.exists() or tmp_link.is_symlink():
        tmp_link.unlink()
    os.symlink(target, tmp_link)
    os.replace(tmp_link, link_path)


def prune_old_releases(releases_dir: Path, keep: int) -> None:
    if not releases_dir.exists():
        return
    dirs = sorted(
        [p for p in releases_dir.iterdir() if p.is_dir() and not p.name.startswith(".")],
        key=lambda p: p.name,
        reverse=True,
    )
    for old in dirs[keep:]:
        shutil.rmtree(old, ignore_errors=True)


def notify_cluster_reload(
    backend_url: str,
    version: str,
    clean_dir: Path,
    snapshot_dir: Path,
    hubs: int,
) -> None:
    endpoint = f"{backend_url.rstrip('/')}/api/v1/cluster/dataset/reload"
    payload = json.dumps(
        {
            "datasetVersion": version,
            "cleanDir": str(clean_dir),
            "snapshotDir": str(snapshot_dir),
            "hubs": hubs,
        }
    ).encode("utf-8")
    req = urllib.request.Request(
        endpoint,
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


OSM_REGIONS = [
    (
        "CH",
        "switzerland-latest.osm.pbf",
        "https://download.geofabrik.de/europe/switzerland-latest.osm.pbf",
        45.75,
        47.88,
        5.85,
        10.60,
    ),
    (
        "CA-QC",
        "quebec-latest.osm.pbf",
        "https://download.geofabrik.de/north-america/canada/quebec-latest.osm.pbf",
        45.15,
        45.95,
        -74.35,
        -73.05,
    ),
]


def extract_osm_places(
    extract_bin: str,
    raw_dir: Path,
    clean_dir: Path,
    tmp_dir: Path,
    skip_fetch: bool,
) -> None:
    if not Path(extract_bin).exists():
        print(f"extract_osm_places binary not found at {extract_bin}, skipping places", flush=True)
        return
    places_csv = clean_dir / "places.csv"
    if places_csv.exists():
        places_csv.unlink()
    tmp_dir.mkdir(parents=True, exist_ok=True)
    appended = False
    try:
        for region, filename, url, min_lat, max_lat, min_lon, max_lon in OSM_REGIONS:
            cached = raw_dir / "osm" / filename
            temp_file = tmp_dir / filename
            pbf_path = cached
            downloaded = False
            if not cached.exists():
                if skip_fetch:
                    print(f"[OSM] {cached} missing and UMSTIEG_SKIP_FETCH set, skipping {region}", flush=True)
                    continue
                print(f"[OSM] Downloading {url} ...", flush=True)
                run_cmd(["curl", "-fsSL", "--retry", "3", "-o", str(temp_file), url])
                pbf_path = temp_file
                downloaded = True
            cmd = [
                extract_bin,
                "--input",
                str(pbf_path),
                "--output",
                str(places_csv),
                "--region",
                region,
                f"--min-lat={min_lat}",
                f"--max-lat={max_lat}",
                f"--min-lon={min_lon}",
                f"--max-lon={max_lon}",
            ]
            if appended:
                cmd.append("--append")
            try:
                run_cmd(cmd)
                appended = True
            finally:
                if downloaded and temp_file.exists():
                    temp_file.unlink()
    finally:
        shutil.rmtree(tmp_dir, ignore_errors=True)


def main() -> int:
    data_root = Path(os.environ.get("UMSTIEG_DATASETS_ROOT", "/data/datasets"))
    raw_dir = Path(os.environ.get("UMSTIEG_RAW_DIR", str(data_root / "raw")))
    backend_url = os.environ.get("UMSTIEG_BACKEND_URL", "http://umstieg-backend:8080")
    backend_bin = os.environ.get("UMSTIEG_BACKEND_BIN", "/usr/local/bin/umstieg-backend")
    extract_places_bin = os.environ.get(
        "UMSTIEG_EXTRACT_PLACES_BIN", "/usr/local/bin/extract_osm_places"
    )
    hubs = int(os.environ.get("UMSTIEG_HUBS", "512"))
    keep_releases = int(os.environ.get("UMSTIEG_KEEP_RELEASES", "3"))
    scripts_dir = Path(os.environ.get("UMSTIEG_SCRIPTS_DIR", "/app/scripts"))
    skip_fetch = os.environ.get("UMSTIEG_SKIP_FETCH", "").strip().lower() in ("1", "true", "yes")
    skip_places = os.environ.get("UMSTIEG_SKIP_OSM_PLACES", "").strip().lower() in (
        "1",
        "true",
        "yes",
    )

    version = os.environ.get(
        "UMSTIEG_RELEASE_VERSION",
        datetime.datetime.now(datetime.timezone.utc).strftime("v%Y%m%d-%H%M%S"),
    )

    releases_dir = data_root / "releases"
    release_dir = releases_dir / version
    clean_ch_dir = release_dir / "clean_ch"
    clean_mtl_dir = release_dir / "clean_montreal"
    clean_dir = release_dir / "clean"
    release_dir.mkdir(parents=True, exist_ok=True)

    fetch_cmd = os.environ.get("UMSTIEG_FETCH_CMD", "").strip()
    if fetch_cmd:
        run_cmd(["/bin/sh", "-c", fetch_cmd])
    elif not skip_fetch:
        run_cmd([sys.executable, str(scripts_dir / "fetch_datasets.py"), "--raw-dir", str(raw_dir)])

    run_cmd(
        [
            sys.executable,
            str(scripts_dir / "clean_datasets.py"),
            "--raw-dir",
            str(raw_dir),
            "--clean-dir",
            str(clean_ch_dir),
        ]
    )

    mtl_raw_dir = raw_dir / "montreal"
    if (mtl_raw_dir / "gtfs").exists() and any((mtl_raw_dir / "gtfs").glob("*.zip")):
        run_cmd(
            [
                sys.executable,
                str(scripts_dir / "clean_montreal.py"),
                "--raw-dir",
                str(mtl_raw_dir),
                "--out-dir",
                str(clean_mtl_dir),
            ]
        )
        run_cmd(
            [
                sys.executable,
                str(scripts_dir / "merge_clean_regions.py"),
                "--base-dir",
                str(clean_ch_dir),
                "--add-dir",
                str(clean_mtl_dir),
                "--out-dir",
                str(clean_dir),
            ]
        )
        shutil.rmtree(clean_ch_dir, ignore_errors=True)
        shutil.rmtree(clean_mtl_dir, ignore_errors=True)
    else:
        os.replace(clean_ch_dir, clean_dir)

    if not skip_places:
        extract_osm_places(
            extract_places_bin,
            raw_dir,
            clean_dir,
            release_dir / ".osm_tmp",
            skip_fetch,
        )

    run_cmd(
        [
            backend_bin,
            "--build-snapshot-only",
            "--clean-dir",
            str(clean_dir),
            "--snapshot-dir",
            str(release_dir),
            "--hubs",
            str(hubs),
        ]
    )

    atomic_symlink(release_dir, data_root / "current")

    if backend_url:
        notify_cluster_reload(backend_url, version, clean_dir, release_dir, hubs)

    prune_old_releases(releases_dir, keep_releases)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
