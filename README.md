# Umstieg

**Umstieg** is an open-source public transit geo-routing application for multimodal journey planning across **Switzerland** and **Greater Montreal**. Built with an HA Rust Transfer Pattern backend (`quorium` + Axum), Angular, Leaflet, and the [SBB Lyne](https://lyne.sbb.ch/) design system, it unifies multi-agency GTFS and GBFS datasets into a fast, minimalist, map-first route planner.

## Features

- **Multimodal Transit & Transfer Visualization** — Inspect itineraries combining rail, metro, REM, tram, bus, shared bikes (PubliBike, BIXI Montréal), and walking legs with platform chips, rail-aligned transfers, and expandable intermediate stops.
- **Multi-Region Station Autocomplete** — Search across 50,503 hub-ranked transit stations in Switzerland and Greater Montreal, with automatic browser geolocation defaulting the origin to your current location and one-tap sample connections.
- **Minimalist Map Cartography** — Abstract Leaflet basemap using Esri Light/Dark Gray Canvas tiles with clickable midpoint line badges (`M1 Verte`, `REM A3-A1`, `747`, `IC81`), interactive leg focusing, and collapsible full-map mode.
- **Multi-Form-Factor UX** — Responsive layouts for desktop (`396px` floating rail), tablet portrait (`344px` rail), mobile portrait (thumb-friendly expandable bottom sheet), and mobile landscape (`316px` compact rail), with a unified details bar and `−15m / Now / +15m` departure stepper.
- **Automatic Dark & Light Theme** — Follows your operating system's `prefers-color-scheme` preference automatically across SBB Lyne components, UI surfaces, map tiles, and route casings (override with `?theme=dark` or `?theme=light`).
- **Transfer-Pattern Data Pipeline** — Python ETL scripts (`scripts/clean_datasets.py`, `scripts/clean_montreal.py`, `scripts/merge_clean_regions.py`) that normalize raw Mobility Database GTFS, GTFS-Flex, GTFS-RT, and GBFS feeds into a unified multi-region schema.

## Screenshots

### Desktop — Trip Details & Map Line Badges (Light)

![Desktop Light Mode — Montreal Trip Details](docs/screenshots/montreal-angrignon-brossard-light.png)

### Mobile Portrait — Selector & Dark Trip Details (`390×844`)

| Mobile Selector & Time Stepper (Light) | Mobile Trip Details (Dark) |
| :---: | :---: |
| ![Mobile Portrait Light Mode](docs/screenshots/montreal-mobile-berri-yul-selector.png) | ![Mobile Portrait Dark Mode](docs/screenshots/montreal-mobile-brossard-udem-dark.png) |

### Additional Form Factors & Themes

| Desktop Dark Theme | Full-Screen Map (Collapsed Panel) |
| :---: | :---: |
| ![Desktop Dark Mode](docs/screenshots/desktop-dark.png) | ![Collapsed Panel Full Map](docs/screenshots/desktop-fullmap.png) |

| Tablet Portrait | Mobile Landscape |
| :---: | :---: |
| ![Tablet Portrait](docs/screenshots/tablet-portrait.png) | ![Mobile Landscape](docs/screenshots/mobile-landscape.png) |

## Getting Started

### Prerequisites

- **Node.js** 22+ and **npm**
- **Rust** 1.88+ and **Cargo** *(for the HA routing backend)*
- **Python** 3.12+ *(optional — only needed to re-run the dataset cleaning scripts)*

### 1. Clone the repository

```bash
git clone https://github.com/Thinking-Dragon/umstieg.git
cd umstieg
```

### 2. Run the Angular web app

A prebuilt multi-region station index (`web/public/data/locations.json`, 50,503 stops across Switzerland & Greater Montreal) is included in the repository so the frontend works immediately.

```bash
cd web
npm install
npm start -- --proxy-config proxy.conf.json
```

Open `http://localhost:4200` in your browser. Allow location access when prompted to default the origin to your current position, pick a preset route, or search any station in Switzerland or Greater Montreal (such as `Zürich HB`, `Bern`, `Station Angrignon`, `Station Brossard`, or `YUL Aéroport Montréal-Trudeau`).

### 3. Build and run the HA Rust routing backend

The backend in `backend/` embeds `quorium` for Raft clustering and replicated state, loads the normalized multi-region timetable with memory-mapped CSV parsing and binary snapshots, precomputes a 512-hub balanced Transfer Pattern index, caches queries across a 64-shard L1 cache + `quorium` L2 store, and exposes the HTTP API via Axum.

```bash
cd backend
cargo run --release -- \
  --http-bind 0.0.0.0:8080 \
  --quorium-bind 127.0.0.1:9100 \
  --clean-dir ../datasets/clean \
  --single-node
```

To run a 3-node HA cluster, omit `--single-node` and pass `--replicas 3 --peers <addr1>,<addr2>,<addr3>` with distinct `--quorium-bind`, `--http-bind`, and `--data-dir` per node.

#### HTTP API Endpoints

- `POST /api/v1/routes` — Multimodal geo-routing (`RouteQueryRequest` -> `RouteQueryResponse`)
- `GET /api/v1/stations/search?q=<query>&limit=<n>` — Ranked station search
- `GET /api/v1/stations/catalog` — Full ranked station catalog for frontend autocomplete
- `GET /api/v1/health` — Node health, Raft leader/membership, dataset counts, and cache stats
- `GET /api/v1/cluster/state` — Replicated `ClusterMetadata`
- `POST /api/v1/cluster/invalidate` — Replicate a `cache_epoch` invalidation across the cluster
- `POST /api/v1/cluster/delays` — Replicate live trip delay/cancellation overlays
- `POST /api/v1/cluster/dataset/reload` — Zero-downtime dataset hot-reload across cluster nodes

#### Benchmarks & Tests

```bash
cd backend
cargo test --release --test cluster_and_api_test
cargo run --release --bin bench_routing
```

Measured on the full Swiss dataset (37,236 stations, 1.26M trips, 20.4M stop times):
- **Uncached Transfer Pattern routing (1T)**: `p50 = 45 µs`, `p99 = 175 µs`, `17,872 QPS`
- **Uncached parallel routing (4 threads)**: `p50 = 54 µs`, `45,732 QPS`
- **L1 sharded cache**: `p50 = 155 ns`, `4.62M QPS`
- **Live HTTP `POST /api/v1/routes`**: `p50 = 240 µs`, `p99 = 703 µs`

On the unified Switzerland + Greater Montreal graph (50,503 stations, 1.55M trips, 512 balanced hubs), live Montreal routes compute in `149–550 µs` uncached.

### 4. Build the frontend for production

```bash
cd web
npm run build
```

Production bundles are written to `web/dist/umstieg-web`.

### 5. Rebuilding the clean transit dataset (optional)

If you have raw Mobility Database feeds under `./datasets/raw`, regenerate and merge the normalized transfer-pattern tables and the web station autocomplete index with:

```bash
python3 scripts/clean_datasets.py --out-dir datasets/clean_ch
python3 scripts/clean_montreal.py --raw-dir datasets/raw/montreal --out-dir datasets/clean_montreal
python3 scripts/merge_clean_regions.py --base-dir datasets/clean_ch --add-dir datasets/clean_montreal --out-dir datasets/clean
python3 scripts/build_web_locations.py
```

Clean outputs are written to `./datasets/clean` and `web/public/data/locations.json`.

## Project Structure

```text
.
├── backend/                     # HA Rust routing backend (quorium + Transfer Patterns + Axum)
│   ├── src/
│   │   ├── api.rs               # Axum HTTP API
│   │   ├── cache.rs             # 64-shard L1 cache + quorium L2 replication
│   │   ├── cluster.rs           # Quorium Raft cluster & replicated state entities
│   │   ├── engine.rs            # Unified routing engine facade & live dataset hot-reload
│   │   ├── loader.rs            # Memory-mapped CSV loader + binary snapshot cache
│   │   ├── model.rs             # CSR transit graph, global GeoGrid, and API DTOs
│   │   ├── transfer_patterns.rs # 512-hub multi-region Scalable Transfer Pattern engine
│   │   └── bin/bench_routing.rs # Performance benchmark
│   └── tests/                   # 3-node Quorium HA cluster & HTTP API integration test
├── docs/screenshots/            # Application screenshots (desktop, tablet, mobile, light & dark)
├── k8s/                         # Kubernetes manifests (3-node backend StatefulSet, 2-node web, CronJob)
├── scripts/
│   ├── clean_datasets.py        # Normalizes raw Swiss GTFS / GBFS feeds
│   ├── clean_montreal.py        # Normalizes 19 Greater Montreal GTFS feeds + BIXI GBFS
│   ├── merge_clean_regions.py   # Merges multiple cleaned regional transit graphs
│   └── build_web_locations.py   # Builds hub-ranked station catalog for web autocomplete
└── web/                         # Angular + SBB Lyne + Leaflet frontend
    ├── proxy.conf.json          # Dev server proxy to local Rust API
    ├── public/data/             # Prebuilt multi-region station autocomplete catalog
    └── src/app/
        ├── components/          # location-autocomplete, trip-map, trip-summary-panel
        ├── models/              # Location and multimodal routing types
        └── services/            # LocationIndex, Geolocation, Routing, Theme
```

## License

Licensed under the [Apache License 2.0](LICENSE).