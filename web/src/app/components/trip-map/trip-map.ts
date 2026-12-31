import {
  AfterViewInit,
  Component,
  ElementRef,
  HostListener,
  OnDestroy,
  effect,
  inject,
  input,
  output,
  untracked,
  viewChild,
} from '@angular/core';
import * as maplibregl from 'maplibre-gl';
import { Protocol } from 'pmtiles';
import type { Feature, FeatureCollection, GeoJsonProperties, LineString, Point, Polygon } from 'geojson';
import {
  SbbMiniButton,
  SbbMiniButtonGroup,
} from '@sbb-esta/lyne-angular/button';
import { GeolocationState, RegionConfig, SelectedPlace } from '../../models/location.model';
import { GoSnapshot } from '../../models/go-navigation.model';
import { Itinerary, TripLeg } from '../../models/routing.model';
import { LocationIndexService } from '../../services/location-index.service';
import { ThemeService } from '../../services/theme.service';
import {
  CAST_SHADOW_SCALES,
  buildUmstiegMapStyle,
  computeShadowVector,
  computeSolarLight,
} from './map-styles';
import { installProceduralMapTextures } from './map-textures';
import { createSilkBloomShaderLayer } from './silk-bloom-shader';

maplibregl.setWorkerUrl('/maplibre-gl-worker.mjs?v=2');

const pmtilesProtocol = new Protocol();
maplibregl.addProtocol('pmtiles', pmtilesProtocol.tile);

const SRC_ALT = 'umstieg-alt-routes';
const SRC_ROUTE = 'umstieg-selected-routes';
const SRC_STOPS = 'umstieg-stops';
const SRC_TRANSFERS = 'umstieg-transfers';
const SRC_GO_CONNECTOR = 'umstieg-go-connector';
const SRC_ACCURACY = 'umstieg-gps-accuracy';

const OVERTURE_BUILDING_LAYER_IDS = [
  'overture-shadow-t1a',
  'overture-shadow-t1b',
  'overture-shadow-t2a',
  'overture-shadow-t2b',
  'overture-shadow-t3a',
  'overture-shadow-t3b',
  'overture-shadow-t4',
  'overture-shadow-part-a',
  'overture-shadow-part-b',
  'overture-building-shadow',
  'overture-building-ink-footprint',
  'overture-building-3d',
  'overture-building-glass-3d',
  'overture-building-roof',
  'overture-building-metal-roof',
  'overture-building-part-3d',
  'overture-building-part-glass-3d',
  'overture-building-part-roof',
];

const EMPTY_FC: FeatureCollection = { type: 'FeatureCollection', features: [] };

function fmtTime(iso: string): string {
  const match = /^\d{4}-\d{2}-\d{2}T(\d{2}:\d{2}):\d{2}[+-]\d{2}:\d{2}$/.exec(iso);
  if (match) {
    return match[1];
  }
  const d = new Date(iso);
  return d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false });
}

function fmtDuration(sec: number): string {
  const mins = Math.max(1, Math.round(sec / 60));
  if (mins < 60) return `${mins} min`;
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  return m ? `${h}h ${m}m` : `${h}h`;
}

function escapeHtml(value: string): string {
  return value
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function buildCirclePolygon(
  lat: number,
  lon: number,
  radiusM: number,
  steps = 36,
): Feature<Polygon> {
  const coords: [number, number][] = [];
  const dLat = radiusM / 111_320;
  const dLon = radiusM / (111_320 * Math.max(0.08, Math.cos((lat * Math.PI) / 180)));
  for (let i = 0; i <= steps; i++) {
    const theta = (i / steps) * Math.PI * 2;
    coords.push([lon + dLon * Math.cos(theta), lat + dLat * Math.sin(theta)]);
  }
  return {
    type: 'Feature',
    properties: {},
    geometry: {
      type: 'Polygon',
      coordinates: [coords],
    },
  };
}

@Component({
  selector: 'app-trip-map',
  standalone: true,
  imports: [SbbMiniButton, SbbMiniButtonGroup],
  templateUrl: './trip-map.html',
  styleUrl: './trip-map.css',
})
export class TripMapComponent implements AfterViewInit, OnDestroy {
  private readonly theme = inject(ThemeService);
  private readonly locationIndex = inject(LocationIndexService);
  private readonly mapContainer =
    viewChild.required<ElementRef<HTMLDivElement>>('mapContainer');

  readonly origin = input<SelectedPlace | null>(null);
  readonly destination = input<SelectedPlace | null>(null);
  readonly geoState = input<GeolocationState>({ status: 'idle' });
  readonly itineraries = input<Itinerary[]>([]);
  readonly selectedItinerary = input<Itinerary | null>(null);
  readonly focusedLegId = input<string | null>(null);
  readonly panelCollapsed = input<boolean>(false);
  readonly isMobilePortrait = input<boolean>(false);
  readonly sheetTall = input<boolean>(false);
  readonly defaultCenter = input<[number, number]>([20, 0]);
  readonly defaultZoom = input<number>(2);
  readonly goSnapshot = input<GoSnapshot | null>(null);
  readonly followUser = input<boolean>(true);

  readonly legClicked = output<string>();
  readonly itineraryClicked = output<Itinerary>();
  readonly locateClicked = output<void>();
  readonly followUserChanged = output<boolean>();

  private map: maplibregl.Map | null = null;
  private styleReady = false;
  private currentThemeDark: boolean | null = null;
  private activePopup: maplibregl.Popup | null = null;
  private deckOverlay: { setProps: (props: Record<string, unknown>) => void } | null = null;
  private deckTile3DLayerCtor: (new (props: Record<string, unknown>) => unknown) | null = null;
  private deckTiles3DLoader: unknown = null;
  private deckLoadingPromise: Promise<void> | null = null;
  private activeLod2Url: string | null = null;
  private lastSolarCoord: [number, number] | null = null;
  private routeOverlayCanvas: HTMLCanvasElement | null = null;
  private routeOverlayCtx: CanvasRenderingContext2D | null = null;
  private overlayAltLines: Array<{
    coords: [number, number][];
    color: string;
    opacity: number;
    width: number;
    isDashed: boolean;
  }> = [];
  private overlayRouteLines: Array<{
    coords: [number, number][];
    color: string;
    opacity: number;
    width: number;
    isDashed: boolean;
  }> = [];
  private overlayStops: [number, number][] = [];
  private overlayTransfers: [number, number][] = [];

  private endpointMarkers: maplibregl.Marker[] = [];
  private routeMarkers: maplibregl.Marker[] = [];
  private altMarkers: maplibregl.Marker[] = [];
  private gpsMarker: maplibregl.Marker | null = null;
  private goBeaconMarker: maplibregl.Marker | null = null;
  private goBeaconEl: HTMLDivElement | null = null;
  private goBeaconConeEl: SVGSVGElement | null = null;
  private goBeaconDotEl: HTMLDivElement | null = null;
  private goTargetMarker: maplibregl.Marker | null = null;

  private legBoundsMap = new Map<string, maplibregl.LngLatBounds>();
  private legById = new Map<string, TripLeg>();
  private altById = new Map<string, Itinerary>();
  private lastFittedKey: string | null = null;
  private lastGoRouteKey = '';
  private wasGoActive = false;
  private smoothedBearing: number | null = null;
  private lastCameraUpdateMs = 0;
  private lastCamState: {
    lat: number;
    lon: number;
    zoom: number;
    pitch: number;
    bearing: number;
    padKey: string;
  } | null = null;

  constructor() {
    effect(() => {
      const dark = this.theme.isDark();
      if (!this.map || this.currentThemeDark === dark) {
        return;
      }
      this.currentThemeDark = dark;
      this.styleReady = false;
      const c = this.map.getCenter();
      this.map.setStyle(buildUmstiegMapStyle(dark, c.lat, c.lng));
    });

    effect(() => {
      const geo = this.geoState();
      const goActive = this.goSnapshot()?.active ?? false;
      this.renderGps(geo, goActive);
    });

    effect(() => {
      const orig = this.origin();
      const dest = this.destination();
      const hasRoutes =
        this.itineraries().length > 0 || this.selectedItinerary() !== null;
      this.renderEndpoints(orig, dest, hasRoutes);
    });

    effect(() => {
      const all = this.itineraries();
      const itin = this.selectedItinerary();
      const focusId = this.focusedLegId();
      const snap = this.goSnapshot();
      const goKey = snap?.active
        ? `go:${snap.activeLegIndex}:${snap.phase === 'arrived' ? 1 : 0}`
        : 'off';
      if (snap?.active && goKey === this.lastGoRouteKey) {
        return;
      }
      this.lastGoRouteKey = goKey;
      this.renderRoutes(all, itin, focusId, snap);
    });

    effect(() => {
      const snap = this.goSnapshot();
      const follow = this.followUser();
      this.panelCollapsed();
      this.isMobilePortrait();
      this.sheetTall();

      const active = snap?.active ?? false;
      if (active && !this.wasGoActive) {
        this.wasGoActive = true;
        this.smoothedBearing = null;
        this.lastCameraUpdateMs = 0;
        this.lastCamState = null;
      } else if (!active && this.wasGoActive) {
        this.wasGoActive = false;
        this.smoothedBearing = null;
        this.lastCamState = null;
        if (this.map) {
          this.map.easeTo({ pitch: 0, bearing: 0, duration: 400 });
        }
      }

      this.renderGoOverlay(snap, follow);
    });

    effect(() => {
      const center = this.defaultCenter();
      const zoom = this.defaultZoom();
      if (
        this.map &&
        !this.origin() &&
        !this.destination() &&
        this.itineraries().length === 0 &&
        this.geoState().status !== 'granted'
      ) {
        this.map.jumpTo({ center: [center[1], center[0]], zoom });
      }
    });
  }

  ngAfterViewInit(): void {
    const el = this.mapContainer().nativeElement;
    const dark = this.theme.isDark();
    this.currentThemeDark = dark;
    const initCenter = this.defaultCenter();

    this.map = new maplibregl.Map({
      container: el,
      style: buildUmstiegMapStyle(dark, initCenter[0], initCenter[1]),
      center: [initCenter[1], initCenter[0]],
      zoom: this.defaultZoom(),
      pitch: 0,
      bearing: 0,
      maxPitch: 68,
      fadeDuration: 0,
      attributionControl: { compact: true },
      canvasContextAttributes: {
        antialias: true,
        powerPreference: 'high-performance',
      },
    });

    this.initRouteOverlayCanvas();

    this.map.on('render', () => {
      this.drawRouteOverlay();
    });

    this.map.on('resize', () => {
      this.resizeRouteOverlay();
      this.drawRouteOverlay();
    });

    this.map.on('styleimagemissing', () => {
      if (this.map) {
        installProceduralMapTextures(this.map, this.theme.isDark());
      }
    });

    this.map.on('error', (e) => {
      const msg = String(e.error?.message ?? '');
      if (msg.includes('AbortError') || msg.includes('Failed to fetch')) {
        return;
      }
      console.error('MapLibre error:', e.error ?? e);
    });

    this.map.on('style.load', () => {
      if (this.map) {
        installProceduralMapTextures(this.map, this.theme.isDark());
      }
      this.styleReady = true;
      this.installCustomLayers();
      this.syncSolarLighting(true);
      this.renderGps(this.geoState(), this.goSnapshot()?.active ?? false);
      this.renderEndpoints(
        this.origin(),
        this.destination(),
        this.itineraries().length > 0 || this.selectedItinerary() !== null,
      );
      this.renderRoutes(
        this.itineraries(),
        this.selectedItinerary(),
        this.focusedLegId(),
        this.goSnapshot(),
      );
      this.renderGoOverlay(this.goSnapshot(), this.followUser());
      void this.syncLod2Overlay();
    });

    this.map.on('moveend', () => {
      this.syncSolarLighting(false);
      void this.syncLod2Overlay();
    });

    this.map.on('zoomend', () => {
      void this.syncLod2Overlay();
    });

    this.map.on('dragstart', (e) => {
      if (e.originalEvent && this.goSnapshot()?.active && this.followUser()) {
        this.followUserChanged.emit(false);
      }
    });

    this.map.on('rotatestart', (e) => {
      if (e.originalEvent && this.goSnapshot()?.active && this.followUser()) {
        this.followUserChanged.emit(false);
      }
    });
  }

  ngOnDestroy(): void {
    this.clearMarkers(this.endpointMarkers);
    this.clearMarkers(this.routeMarkers);
    this.clearMarkers(this.altMarkers);
    this.gpsMarker?.remove();
    this.goBeaconMarker?.remove();
    this.goTargetMarker?.remove();
    this.activePopup?.remove();
    this.routeOverlayCanvas?.remove();
    this.routeOverlayCanvas = null;
    this.routeOverlayCtx = null;
    if (this.map && this.deckOverlay) {
      try {
        this.map.removeControl(this.deckOverlay as unknown as maplibregl.IControl);
      } catch {}
    }
    this.deckOverlay = null;
    this.map?.remove();
    this.map = null;
  }

  private initRouteOverlayCanvas(): void {
    if (!this.map) return;
    const canvas = document.createElement('canvas');
    canvas.style.position = 'absolute';
    canvas.style.inset = '0';
    canvas.style.width = '100%';
    canvas.style.height = '100%';
    canvas.style.pointerEvents = 'none';
    this.map.getCanvasContainer().appendChild(canvas);
    this.routeOverlayCanvas = canvas;
    this.routeOverlayCtx = canvas.getContext('2d');
    this.resizeRouteOverlay();
  }

  private resizeRouteOverlay(): void {
    if (!this.map || !this.routeOverlayCanvas) return;
    const container = this.map.getContainer();
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    const w = Math.max(1, container.clientWidth);
    const h = Math.max(1, container.clientHeight);
    const targetW = Math.round(w * dpr);
    const targetH = Math.round(h * dpr);
    if (this.routeOverlayCanvas.width !== targetW || this.routeOverlayCanvas.height !== targetH) {
      this.routeOverlayCanvas.width = targetW;
      this.routeOverlayCanvas.height = targetH;
    }
  }

  private traceProjectedPolyline(
    ctx: CanvasRenderingContext2D,
    coords: [number, number][],
    w: number,
    h: number,
  ): boolean {
    if (!this.map || coords.length < 2) return false;
    const limitW = w * 3.5;
    const limitH = h * 3.5;
    let started = false;
    let hasSegment = false;
    ctx.beginPath();
    for (let i = 0; i < coords.length; i++) {
      const pt = this.map.project(coords[i]);
      const valid =
        Number.isFinite(pt.x) &&
        Number.isFinite(pt.y) &&
        Math.abs(pt.x) < limitW &&
        Math.abs(pt.y) < limitH;
      if (!valid) {
        started = false;
        continue;
      }
      if (!started) {
        ctx.moveTo(pt.x, pt.y);
        started = true;
      } else {
        ctx.lineTo(pt.x, pt.y);
        hasSegment = true;
      }
    }
    return hasSegment;
  }

  private drawRouteOverlay(): void {
    const canvas = this.routeOverlayCanvas;
    const ctx = this.routeOverlayCtx;
    if (!this.map || !canvas || !ctx) return;

    this.resizeRouteOverlay();
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    const w = canvas.width / dpr;
    const h = canvas.height / dpr;

    ctx.save();
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);

    if (
      this.overlayAltLines.length === 0 &&
      this.overlayRouteLines.length === 0 &&
      this.overlayStops.length === 0 &&
      this.overlayTransfers.length === 0
    ) {
      ctx.restore();
      return;
    }

    const dark = this.theme.isDark();
    const casingColor = dark ? '#0b1220' : '#ffffff';
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';

    const isOverview = this.overlayRouteLines.length === 0;
    for (const alt of this.overlayAltLines) {
      if (!this.traceProjectedPolyline(ctx, alt.coords, w, h)) continue;
      const coreWidth = isOverview ? alt.width + 1.4 : alt.width + 0.4;
      const outerWidth = isOverview ? coreWidth + 5.2 : coreWidth + 3.8;

      ctx.save();
      ctx.setLineDash([]);
      ctx.globalAlpha = isOverview ? 0.92 : Math.min(0.68, alt.opacity * 0.95);
      if (isOverview) {
        ctx.shadowColor = dark ? 'rgba(0, 0, 0, 0.65)' : 'rgba(15, 23, 42, 0.3)';
        ctx.shadowBlur = 7;
        ctx.shadowOffsetY = 2;
      }
      ctx.strokeStyle = casingColor;
      ctx.lineWidth = outerWidth;
      ctx.stroke();
      ctx.restore();

      ctx.save();
      ctx.setLineDash(alt.isDashed ? [1, 9] : []);
      ctx.globalAlpha = isOverview ? 0.92 : Math.min(0.76, alt.opacity);
      ctx.strokeStyle = alt.color;
      ctx.lineWidth = coreWidth;
      ctx.stroke();
      ctx.restore();
    }

    for (const line of this.overlayRouteLines) {
      if (!this.traceProjectedPolyline(ctx, line.coords, w, h)) continue;
      const coreWidth = line.isDashed ? line.width + 1.2 : line.width + 1.4;
      const outerWidth = line.isDashed ? coreWidth + 5.5 : coreWidth + 6.0;

      ctx.save();
      ctx.setLineDash([]);
      ctx.globalAlpha = Math.min(0.96, line.opacity);
      ctx.shadowColor = dark ? 'rgba(0, 0, 0, 0.72)' : 'rgba(15, 23, 42, 0.36)';
      ctx.shadowBlur = 9;
      ctx.shadowOffsetX = 0;
      ctx.shadowOffsetY = 3;
      ctx.strokeStyle = casingColor;
      ctx.lineWidth = outerWidth;
      ctx.stroke();
      ctx.restore();

      ctx.save();
      ctx.setLineDash(line.isDashed ? [1, 10] : []);
      ctx.globalAlpha = Math.min(0.96, line.opacity);
      ctx.strokeStyle = line.color;
      ctx.lineWidth = coreWidth;
      ctx.stroke();
      ctx.restore();
    }

    ctx.setLineDash([]);
    ctx.globalAlpha = 1;
    for (const coord of this.overlayStops) {
      const pt = this.map.project(coord);
      if (pt.x < -20 || pt.x > w + 20 || pt.y < -20 || pt.y > h + 20) continue;
      ctx.beginPath();
      ctx.arc(pt.x, pt.y, 4.5, 0, Math.PI * 2);
      ctx.fillStyle = dark ? '#182132' : '#ffffff';
      ctx.fill();
      ctx.lineWidth = 2.4;
      ctx.strokeStyle = dark ? '#e2e8f0' : '#334155';
      ctx.stroke();
    }

    for (const coord of this.overlayTransfers) {
      const pt = this.map.project(coord);
      if (pt.x < -20 || pt.x > w + 20 || pt.y < -20 || pt.y > h + 20) continue;
      ctx.save();
      ctx.shadowColor = dark ? 'rgba(0, 0, 0, 0.65)' : 'rgba(15, 23, 42, 0.32)';
      ctx.shadowBlur = 6;
      ctx.shadowOffsetY = 2;
      ctx.beginPath();
      ctx.arc(pt.x, pt.y, 7.5, 0, Math.PI * 2);
      ctx.fillStyle = dark ? '#182132' : '#ffffff';
      ctx.fill();
      ctx.lineWidth = 3.5;
      ctx.strokeStyle = dark ? '#f8fafc' : '#1e293b';
      ctx.stroke();
      ctx.restore();
    }

    ctx.restore();
  }

  private syncSolarLighting(force: boolean): void {
    if (!this.map || !this.styleReady) {
      return;
    }
    const c = this.map.getCenter();
    if (
      !force &&
      this.lastSolarCoord &&
      Math.abs(c.lat - this.lastSolarCoord[0]) < 1 &&
      Math.abs(c.lng - this.lastSolarCoord[1]) < 1
    ) {
      return;
    }
    this.lastSolarCoord = [c.lat, c.lng];
    const light = computeSolarLight(this.theme.isDark(), c.lat, c.lng);
    this.map.setLight(light);

    const [sx, sy] = computeShadowVector(c.lat, c.lng);
    for (const [id, mult] of CAST_SHADOW_SCALES) {
      if (this.map.getLayer(id)) {
        this.map.setPaintProperty(id, 'fill-translate', [
          Number((sx * mult).toFixed(2)),
          Number((sy * mult).toFixed(2)),
        ]);
      }
    }
  }

  private findLod2Region(lat: number, lon: number, zoom: number): RegionConfig | null {
    for (const region of this.locationIndex.regions()) {
      const cfg = region.tiles3d;
      if (!cfg || zoom < cfg.minZoom) {
        continue;
      }
      const [minLat, maxLat, minLon, maxLon] = region.bbox;
      if (lat >= minLat && lat <= maxLat && lon >= minLon && lon <= maxLon) {
        return region;
      }
    }
    return null;
  }

  private setOvertureBuildingVisibility(visible: boolean): void {
    if (!this.map || !this.styleReady) {
      return;
    }
    const vis = visible ? 'visible' : 'none';
    for (const id of OVERTURE_BUILDING_LAYER_IDS) {
      if (this.map.getLayer(id)) {
        this.map.setLayoutProperty(id, 'visibility', vis);
      }
    }
  }

  private async ensureDeckOverlay(): Promise<void> {
    if (this.deckOverlay && this.deckTile3DLayerCtor && this.deckTiles3DLoader) {
      return;
    }
    if (!this.deckLoadingPromise) {
      this.deckLoadingPromise = (async () => {
        const [{ MapboxOverlay }, { Tile3DLayer }, { Tiles3DLoader }] = await Promise.all([
          import('@deck.gl/mapbox'),
          import('@deck.gl/geo-layers'),
          import('@loaders.gl/3d-tiles'),
        ]);
        this.deckTile3DLayerCtor = Tile3DLayer as unknown as new (
          props: Record<string, unknown>,
        ) => unknown;
        this.deckTiles3DLoader = Tiles3DLoader;
        if (this.map && !this.deckOverlay) {
          const overlay = new MapboxOverlay({ interleaved: false, layers: [] });
          this.map.addControl(overlay as unknown as maplibregl.IControl);
          this.deckOverlay = overlay as unknown as {
            setProps: (props: Record<string, unknown>) => void;
          };
        }
      })();
    }
    await this.deckLoadingPromise;
  }

  private async syncLod2Overlay(): Promise<void> {
    if (!this.map || !this.styleReady) {
      return;
    }

    const center = this.map.getCenter();
    const zoom = this.map.getZoom();
    const region = this.findLod2Region(center.lat, center.lng, zoom);
    if (!region?.tiles3d) {
      if (this.activeLod2Url !== null) {
        this.deckOverlay?.setProps({ layers: [] });
        this.activeLod2Url = null;
        this.setOvertureBuildingVisibility(true);
      }
      return;
    }

    const url = region.tiles3d.url;
    if (this.activeLod2Url === url) {
      return;
    }

    try {
      await this.ensureDeckOverlay();
    } catch {
      return;
    }

    if (!this.map || !this.deckOverlay || !this.deckTile3DLayerCtor) {
      return;
    }

    this.activeLod2Url = url;

    const layer = new this.deckTile3DLayerCtor({
      id: `umstieg-lod2-${region.id}`,
      data: url,
      loader: this.deckTiles3DLoader,
      loadOptions: {
        '3d-tiles': {
          isTileset: true,
        },
      },
      opacity: 0.96,
      pickable: false,
      onTileLoad: () => {
        if (this.activeLod2Url === url) {
          this.setOvertureBuildingVisibility(false);
        }
      },
    });

    this.deckOverlay.setProps({ layers: [layer] });
  }

  @HostListener('window:resize')
  onWindowResize(): void {
    this.map?.resize();
  }

  zoomIn(): void {
    this.map?.zoomIn({ duration: 220 });
  }

  zoomOut(): void {
    this.map?.zoomOut({ duration: 220 });
  }

  centerOnUser(): void {
    const snap = this.goSnapshot();
    if (snap?.active && snap.position) {
      this.followUserChanged.emit(true);
      this.lastCameraUpdateMs = 0;
      this.lastCamState = null;
      this.renderGoOverlay(snap, true);
      return;
    }
    const g = this.geoState();
    if (g.status === 'granted' && g.lat !== undefined && g.lon !== undefined) {
      this.map?.flyTo({
        center: [g.lon, g.lat],
        zoom: 13.5,
        padding: this.computeMapPadding(false),
        duration: 700,
      });
    } else {
      this.locateClicked.emit();
    }
  }

  fitCurrentRoute(): void {
    const itin = this.selectedItinerary();
    if (itin) {
      if (this.goSnapshot()?.active) {
        this.followUserChanged.emit(false);
      }
      this.fitItinerariesBounds([itin]);
      return;
    }
    const all = this.itineraries();
    if (all.length > 0) {
      this.fitItinerariesBounds(all);
      return;
    }
    const o = this.origin();
    const d = this.destination();
    if (o && d && this.map) {
      const bounds = new maplibregl.LngLatBounds();
      bounds.extend([o.lon, o.lat]);
      bounds.extend([d.lon, d.lat]);
      this.fitBoundsWithPanels(bounds);
    }
  }

  private installCustomLayers(): void {
    if (!this.map) return;
    const map = this.map;
    const dark = this.theme.isDark();
    const casingColor = dark ? '#111524' : '#ffffff';

    if (map.getLayer('water-label') && !map.getLayer('umstieg-silk-bloom-shader')) {
      map.addLayer(
        createSilkBloomShaderLayer(() => this.theme.isDark()),
        'water-label',
      );
    }

    map.addSource(SRC_ACCURACY, { type: 'geojson', data: EMPTY_FC });
    map.addSource(SRC_ALT, { type: 'geojson', data: EMPTY_FC });
    map.addSource(SRC_ROUTE, { type: 'geojson', data: EMPTY_FC });
    map.addSource(SRC_GO_CONNECTOR, { type: 'geojson', data: EMPTY_FC });
    map.addSource(SRC_STOPS, { type: 'geojson', data: EMPTY_FC });
    map.addSource(SRC_TRANSFERS, { type: 'geojson', data: EMPTY_FC });

    map.addLayer({
      id: 'umstieg-gps-accuracy-fill',
      type: 'fill',
      source: SRC_ACCURACY,
      paint: {
        'fill-color': ['coalesce', ['get', 'color'], '#2563eb'],
        'fill-opacity': 0.12,
      },
    });
    map.addLayer({
      id: 'umstieg-gps-accuracy-ring',
      type: 'line',
      source: SRC_ACCURACY,
      paint: {
        'line-color': ['coalesce', ['get', 'color'], '#2563eb'],
        'line-width': 1.2,
        'line-opacity': 0.36,
      },
    });

    map.addLayer({
      id: 'umstieg-alt-casing',
      type: 'line',
      source: SRC_ALT,
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': casingColor,
        'line-width': ['get', 'casingWidth'],
        'line-opacity': ['get', 'casingOpacity'],
      },
    });
    map.addLayer({
      id: 'umstieg-alt-line',
      type: 'line',
      source: SRC_ALT,
      filter: ['!=', ['get', 'isDashed'], true],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': ['get', 'color'],
        'line-width': ['get', 'width'],
        'line-opacity': ['get', 'opacity'],
      },
    });
    map.addLayer({
      id: 'umstieg-alt-walk',
      type: 'line',
      source: SRC_ALT,
      filter: ['==', ['get', 'isDashed'], true],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': ['get', 'color'],
        'line-width': ['get', 'width'],
        'line-opacity': ['get', 'opacity'],
        'line-dasharray': [1.6, 2],
      },
    });

    map.addLayer({
      id: 'umstieg-route-shadow',
      type: 'line',
      source: SRC_ROUTE,
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': dark ? 'rgba(5, 8, 18, 0.48)' : 'rgba(35, 44, 69, 0.22)',
        'line-width': ['+', ['get', 'casingWidth'], 3],
        'line-blur': 3,
        'line-translate': [0, 3],
        'line-opacity': ['get', 'casingOpacity'],
      },
    });
    map.addLayer({
      id: 'umstieg-route-casing',
      type: 'line',
      source: SRC_ROUTE,
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': casingColor,
        'line-width': ['get', 'casingWidth'],
        'line-opacity': ['get', 'casingOpacity'],
      },
    });
    map.addLayer({
      id: 'umstieg-route-line',
      type: 'line',
      source: SRC_ROUTE,
      filter: ['!=', ['get', 'isDashed'], true],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': ['get', 'color'],
        'line-width': ['get', 'width'],
        'line-opacity': ['get', 'opacity'],
      },
    });
    map.addLayer({
      id: 'umstieg-route-walk',
      type: 'line',
      source: SRC_ROUTE,
      filter: ['==', ['get', 'isDashed'], true],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': ['get', 'color'],
        'line-width': ['get', 'width'],
        'line-opacity': ['get', 'opacity'],
        'line-dasharray': [1.5, 2.1],
      },
    });

    map.addLayer({
      id: 'umstieg-go-connector-line',
      type: 'line',
      source: SRC_GO_CONNECTOR,
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': '#2563eb',
        'line-width': 3.5,
        'line-opacity': 0.82,
        'line-dasharray': [1.2, 2],
      },
    });

    map.addLayer({
      id: 'umstieg-stops-layer',
      type: 'circle',
      source: SRC_STOPS,
      paint: {
        'circle-radius': 4.5,
        'circle-color': dark ? '#1e2126' : '#ffffff',
        'circle-stroke-width': 2,
        'circle-stroke-color': dark ? '#cbd2dc' : '#444444',
      },
    });

    map.addLayer({
      id: 'umstieg-transfers-layer',
      type: 'circle',
      source: SRC_TRANSFERS,
      paint: {
        'circle-radius': 7,
        'circle-color': dark ? '#1e2126' : '#ffffff',
        'circle-stroke-width': 3.5,
        'circle-stroke-color': dark ? '#f5f6f7' : '#212121',
      },
    });

    const interactiveLayers = [
      'umstieg-alt-line',
      'umstieg-alt-walk',
      'umstieg-route-line',
      'umstieg-route-walk',
      'umstieg-stops-layer',
      'umstieg-transfers-layer',
    ];
    for (const layerId of interactiveLayers) {
      map.on('mouseenter', layerId, () => {
        map.getCanvas().style.cursor = 'pointer';
      });
      map.on('mouseleave', layerId, () => {
        map.getCanvas().style.cursor = '';
      });
    }

    const onAltClick = (e: maplibregl.MapLayerMouseEvent) => {
      const id = e.features?.[0]?.properties?.['itineraryId'];
      if (typeof id === 'string') {
        const alt = this.altById.get(id);
        if (alt) this.itineraryClicked.emit(alt);
      }
    };
    map.on('click', 'umstieg-alt-line', onAltClick);
    map.on('click', 'umstieg-alt-walk', onAltClick);

    const onLegClick = (e: maplibregl.MapLayerMouseEvent) => {
      const legId = e.features?.[0]?.properties?.['legId'];
      if (typeof legId === 'string') {
        const leg = this.legById.get(legId);
        if (leg) {
          this.showPopup(e.lngLat, this.buildLegPopup(leg));
        }
        this.legClicked.emit(legId);
      }
    };
    map.on('click', 'umstieg-route-line', onLegClick);
    map.on('click', 'umstieg-route-walk', onLegClick);

    map.on('click', 'umstieg-stops-layer', (e) => {
      const props = e.features?.[0]?.properties;
      if (!props) return;
      const html = `<div class="umstieg-map-popup-title">${escapeHtml(String(props['name'] ?? ''))}</div>
        <div class="umstieg-map-popup-meta">${escapeHtml(String(props['meta'] ?? ''))}</div>`;
      this.showPopup(e.lngLat, html);
    });

    map.on('click', 'umstieg-transfers-layer', (e) => {
      const props = e.features?.[0]?.properties;
      if (!props) return;
      const html = `<div class="umstieg-map-popup-title">${escapeHtml(String(props['title'] ?? ''))}</div>
        <div class="umstieg-map-popup-meta">${escapeHtml(String(props['meta'] ?? ''))}</div>`;
      this.showPopup(e.lngLat, html);
    });
  }

  private setGeoJson(sourceId: string, data: FeatureCollection): void {
    if (!this.map || !this.styleReady) return;
    const src = this.map.getSource(sourceId) as maplibregl.GeoJSONSource | undefined;
    src?.setData(data);
  }

  private showPopup(lngLat: maplibregl.LngLatLike, html: string): void {
    if (!this.map) return;
    this.activePopup?.remove();
    this.activePopup = new maplibregl.Popup({ closeButton: true, offset: 10 })
      .setLngLat(lngLat)
      .setHTML(html)
      .addTo(this.map);
  }

  private clearMarkers(list: maplibregl.Marker[]): void {
    for (const m of list) {
      m.remove();
    }
    list.length = 0;
  }

  private renderGps(geo: GeolocationState, goActive: boolean): void {
    if (!this.map) return;
    this.gpsMarker?.remove();
    this.gpsMarker = null;

    if (
      goActive ||
      geo.status !== 'granted' ||
      geo.lat === undefined ||
      geo.lon === undefined
    ) {
      if (!goActive) {
        this.setGeoJson(SRC_ACCURACY, EMPTY_FC);
      }
      return;
    }

    const accuracy = Math.min(geo.accuracyM ?? 80, 1200);
    const circle = buildCirclePolygon(geo.lat, geo.lon, accuracy);
    circle.properties = { color: '#2563eb' };
    this.setGeoJson(SRC_ACCURACY, {
      type: 'FeatureCollection',
      features: [circle],
    });

    const el = document.createElement('div');
    el.className = 'umstieg-marker-gps';
    const lat = geo.lat;
    const lon = geo.lon;
    el.addEventListener('click', (ev) => {
      ev.stopPropagation();
      this.showPopup(
        [lon, lat],
        `<div class="umstieg-map-popup-title">Your Location</div>
         <div class="umstieg-map-popup-meta">${lat.toFixed(5)}, ${lon.toFixed(5)}</div>`,
      );
    });
    this.gpsMarker = new maplibregl.Marker({ element: el, anchor: 'center' })
      .setLngLat([lon, lat])
      .addTo(this.map);

    const shouldFly = untracked(
      () =>
        !this.destination() &&
        !this.selectedItinerary() &&
        this.itineraries().length === 0,
    );
    if (shouldFly && this.locationIndex.regionForCoords(lat, lon)) {
      this.map.flyTo({ center: [lon, lat], zoom: 12.5, duration: 800 });
    }
  }

  private renderGoOverlay(
    snap: GoSnapshot | null,
    follow: boolean,
  ): void {
    if (!this.map) return;

    if (!snap || !snap.active) {
      this.goBeaconMarker?.remove();
      this.goBeaconMarker = null;
      this.goBeaconEl = null;
      this.goBeaconConeEl = null;
      this.goBeaconDotEl = null;
      this.goTargetMarker?.remove();
      this.goTargetMarker = null;
      this.setGeoJson(SRC_GO_CONNECTOR, EMPTY_FC);
      this.setGeoJson(SRC_ACCURACY, EMPTY_FC);
      return;
    }

    if (snap.targetPoint && snap.phase !== 'arrived') {
      const [tLat, tLon] = snap.targetPoint;
      if (!this.goTargetMarker) {
        const el = document.createElement('div');
        el.className = 'umstieg-go-target';
        this.goTargetMarker = new maplibregl.Marker({
          element: el,
          anchor: 'center',
          pitchAlignment: 'map',
          rotationAlignment: 'map',
        })
          .setLngLat([tLon, tLat])
          .addTo(this.map);
      } else {
        this.goTargetMarker.setLngLat([tLon, tLat]);
      }
    } else {
      this.goTargetMarker?.remove();
      this.goTargetMarker = null;
    }

    const pos = snap.position;
    if (!pos) {
      this.goBeaconMarker?.remove();
      this.goBeaconMarker = null;
      this.setGeoJson(SRC_GO_CONNECTOR, EMPTY_FC);
      this.setGeoJson(SRC_ACCURACY, EMPTY_FC);
      return;
    }

    const rawHeading =
      typeof pos.headingDeg === 'number' &&
      !Number.isNaN(pos.headingDeg) &&
      (pos.simulated || pos.speedMps === null || pos.speedMps === undefined || pos.speedMps >= 0.7)
        ? pos.headingDeg
        : snap.bearingToTargetDeg;

    const prevCam = this.lastCamState;
    const movedLatLon =
      !prevCam ||
      Math.abs(pos.lat - prevCam.lat) > 1.5e-5 ||
      Math.abs(pos.lon - prevCam.lon) > 1.5e-5;

    if (movedLatLon) {
      if (snap.snappedPoint && !snap.farFromRoute) {
        const dLat = (snap.snappedPoint[0] - pos.lat) * 111_320;
        const dLon =
          (snap.snappedPoint[1] - pos.lon) *
          111_320 *
          Math.cos((pos.lat * Math.PI) / 180);
        const gapM = Math.hypot(dLat, dLon);
        if (gapM > 18 && gapM < 8_000) {
          this.setGeoJson(SRC_GO_CONNECTOR, {
            type: 'FeatureCollection',
            features: [
              {
                type: 'Feature',
                properties: {},
                geometry: {
                  type: 'LineString',
                  coordinates: [
                    [pos.lon, pos.lat],
                    [snap.snappedPoint[1], snap.snappedPoint[0]],
                  ],
                },
              },
            ],
          });
        } else {
          this.setGeoJson(SRC_GO_CONNECTOR, EMPTY_FC);
        }
      } else {
        this.setGeoJson(SRC_GO_CONNECTOR, EMPTY_FC);
      }

      const accuracy = Math.min(pos.accuracyM ?? 22, 350);
      const accPoly = buildCirclePolygon(pos.lat, pos.lon, accuracy);
      accPoly.properties = { color: pos.simulated ? '#0284c7' : '#2563eb' };
      this.setGeoJson(SRC_ACCURACY, {
        type: 'FeatureCollection',
        features: [accPoly],
      });
    }

    if (!this.goBeaconMarker) {
      const wrap = document.createElement('div');
      wrap.className = 'umstieg-go-beacon-wrap';

      const cone = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
      cone.setAttribute('class', 'umstieg-go-cone');
      cone.setAttribute('viewBox', '0 0 44 44');
      cone.setAttribute('aria-hidden', 'true');
      const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
      path.setAttribute('d', 'M22 1 L34 21 A14 14 0 0 1 10 21 Z');
      path.setAttribute('fill', 'rgba(37, 99, 235, 0.34)');
      cone.appendChild(path);

      const dot = document.createElement('div');
      dot.className = pos.simulated
        ? 'umstieg-go-dot umstieg-go-dot--sim'
        : 'umstieg-go-dot';

      wrap.appendChild(cone);
      wrap.appendChild(dot);

      this.goBeaconEl = wrap;
      this.goBeaconConeEl = cone;
      this.goBeaconDotEl = dot;
      this.goBeaconMarker = new maplibregl.Marker({
        element: wrap,
        anchor: 'center',
        pitchAlignment: 'map',
        rotationAlignment: 'map',
      })
        .setLngLat([pos.lon, pos.lat])
        .addTo(this.map);
    } else {
      this.goBeaconMarker.setLngLat([pos.lon, pos.lat]);
      if (this.goBeaconDotEl) {
        this.goBeaconDotEl.className = pos.simulated
          ? 'umstieg-go-dot umstieg-go-dot--sim'
          : 'umstieg-go-dot';
      }
    }

    if (this.goBeaconConeEl) {
      if (rawHeading !== null && rawHeading !== undefined) {
        this.goBeaconConeEl.style.display = '';
        this.goBeaconConeEl.style.transform = `rotate(${Math.round(rawHeading)}deg)`;
      } else {
        this.goBeaconConeEl.style.display = 'none';
      }
    }

    if (follow && !snap.farFromRoute) {
      const activeMode = snap.activeLeg?.mode;
      const isFlight = activeMode === 'flight';
      const isAirportProc = activeMode === 'airport_process';
      const isWalk =
        snap.phase === 'walking' || snap.phase === 'approaching_start';
      const targetZoom = isFlight
        ? 3.8
        : isAirportProc
          ? 16.0
          : isWalk
            ? 16.6
            : 14.6;
      const targetPitch = isFlight ? 26 : isWalk ? 52 : 48;

      let targetBearing = 0;
      if (!isFlight && rawHeading !== null && rawHeading !== undefined) {
        if (this.smoothedBearing === null || !snap.simPlaying) {
          this.smoothedBearing = rawHeading;
        } else {
          const delta = ((rawHeading - this.smoothedBearing + 540) % 360) - 180;
          this.smoothedBearing = (this.smoothedBearing + delta * 0.45 + 360) % 360;
        }
        targetBearing = this.smoothedBearing;
      } else {
        this.smoothedBearing = null;
      }

      const padding = this.computeMapPadding(true);
      const padKey = `${padding.top}:${padding.right}:${padding.bottom}:${padding.left}`;
      const bearingDiff = prevCam
        ? Math.abs(((targetBearing - prevCam.bearing + 540) % 360) - 180)
        : 999;
      const camChanged =
        movedLatLon ||
        !prevCam ||
        Math.abs(targetZoom - prevCam.zoom) > 0.05 ||
        Math.abs(targetPitch - prevCam.pitch) > 1 ||
        bearingDiff > 2 ||
        padKey !== prevCam.padKey;

      if (!camChanged) {
        return;
      }

      const now = performance.now();
      if (snap.simPlaying && now - this.lastCameraUpdateMs < 320) {
        return;
      }
      this.lastCameraUpdateMs = now;
      this.lastCamState = {
        lat: pos.lat,
        lon: pos.lon,
        zoom: targetZoom,
        pitch: targetPitch,
        bearing: targetBearing,
        padKey,
      };

      const bigJump =
        !prevCam ||
        Math.abs(pos.lat - prevCam.lat) > 0.004 ||
        Math.abs(pos.lon - prevCam.lon) > 0.004;

      if (bigJump && pos.simulated && !snap.simPlaying) {
        this.map.jumpTo({
          center: [pos.lon, pos.lat],
          zoom: targetZoom,
          pitch: targetPitch,
          bearing: targetBearing,
          padding,
        });
      } else {
        this.map.easeTo({
          center: [pos.lon, pos.lat],
          zoom: targetZoom,
          pitch: targetPitch,
          bearing: targetBearing,
          padding,
          duration: 300,
          essential: true,
        });
      }
    }
  }

  private renderEndpoints(
    origin: SelectedPlace | null,
    destination: SelectedPlace | null,
    hasRoutes: boolean,
  ): void {
    if (!this.map) return;
    this.clearMarkers(this.endpointMarkers);

    if (origin) {
      const el = document.createElement('div');
      el.className = 'umstieg-marker-pin umstieg-marker-pin--origin';
      el.textContent = 'A';
      el.addEventListener('click', (ev) => {
        ev.stopPropagation();
        this.showPopup(
          [origin.lon, origin.lat],
          `<div class="umstieg-map-popup-title">${escapeHtml(origin.label)}</div>
           <div class="umstieg-map-popup-meta">Origin · ${escapeHtml(origin.subtitle)}</div>`,
        );
      });
      this.endpointMarkers.push(
        new maplibregl.Marker({ element: el, anchor: 'center' })
          .setLngLat([origin.lon, origin.lat])
          .addTo(this.map),
      );
    }

    if (destination) {
      const el = document.createElement('div');
      el.className = 'umstieg-marker-pin umstieg-marker-pin--dest';
      el.textContent = 'B';
      el.addEventListener('click', (ev) => {
        ev.stopPropagation();
        this.showPopup(
          [destination.lon, destination.lat],
          `<div class="umstieg-map-popup-title">${escapeHtml(destination.label)}</div>
           <div class="umstieg-map-popup-meta">Destination · ${escapeHtml(destination.subtitle)}</div>`,
        );
      });
      this.endpointMarkers.push(
        new maplibregl.Marker({ element: el, anchor: 'center' })
          .setLngLat([destination.lon, destination.lat])
          .addTo(this.map),
      );
    }

    if (!hasRoutes) {
      if (origin && destination) {
        const bounds = new maplibregl.LngLatBounds();
        bounds.extend([origin.lon, origin.lat]);
        bounds.extend([destination.lon, destination.lat]);
        this.fitBoundsWithPanels(bounds);
      } else if (origin && origin.kind !== 'current_location') {
        this.map.flyTo({
          center: [origin.lon, origin.lat],
          zoom: 13,
          padding: this.computeMapPadding(false),
          duration: 650,
        });
      } else if (destination) {
        this.map.flyTo({
          center: [destination.lon, destination.lat],
          zoom: 13,
          padding: this.computeMapPadding(false),
          duration: 650,
        });
      }
    }
  }

  private renderRoutes(
    itineraries: Itinerary[],
    selected: Itinerary | null,
    focusedLegId: string | null,
    goSnap: GoSnapshot | null,
  ): void {
    if (!this.map) return;
    this.clearMarkers(this.altMarkers);
    this.clearMarkers(this.routeMarkers);
    this.legBoundsMap.clear();
    this.legById.clear();
    this.altById.clear();

    if (itineraries.length === 0 && !selected) {
      this.lastFittedKey = null;
      this.overlayAltLines = [];
      this.overlayRouteLines = [];
      this.overlayStops = [];
      this.overlayTransfers = [];
      this.setGeoJson(SRC_ALT, EMPTY_FC);
      this.setGeoJson(SRC_ROUTE, EMPTY_FC);
      this.setGeoJson(SRC_STOPS, EMPTY_FC);
      this.setGeoJson(SRC_TRANSFERS, EMPTY_FC);
      this.drawRouteOverlay();
      return;
    }

    const dark = this.theme.isDark();
    const goActive = goSnap?.active ?? false;

    const altFeatures: Feature<LineString>[] = [];
    const nextAltOverlay: typeof this.overlayAltLines = [];
    const alternatives = goActive
      ? []
      : itineraries.filter((it) => !selected || it.id !== selected.id);
    const referencePoints = selected ? this.collectItineraryPoints(selected) : [];
    const avoidPoints: [number, number][] = [];
    const orig = untracked(() => this.origin());
    const dest = untracked(() => this.destination());
    if (orig) avoidPoints.push([orig.lat, orig.lon]);
    if (dest) avoidPoints.push([dest.lat, dest.lon]);
    if (selected) {
      for (const leg of selected.legs) {
        if (leg.mode !== 'walk' && leg.lineShortName && leg.distanceM >= 1500 && leg.geometry.length >= 2) {
          avoidPoints.push(this.polylineMidpoint(leg.geometry));
        }
      }
    }
    const fastestSec = itineraries.reduce(
      (min, it) => Math.min(min, it.totalDurationSec),
      Number.POSITIVE_INFINITY,
    );

    for (let idx = 0; idx < alternatives.length; idx++) {
      const alt = alternatives[idx];
      this.altById.set(alt.id, alt);
      const baseOpacity = selected ? (dark ? 0.48 : 0.42) : dark ? 0.62 : 0.54;
      const casingOpacity = selected ? 0.45 : 0.6;

      for (const leg of alt.legs) {
        if (leg.geometry.length < 2) continue;
        const strokeColor =
          leg.mode === 'walk' ? (dark ? '#93c5fd' : '#3b82f6') : leg.color;
        const coords: [number, number][] = leg.geometry.map(([la, lo]) => [lo, la]);
        const width = leg.isDashed ? 3 : 4.5;
        altFeatures.push({
          type: 'Feature',
          properties: {
            itineraryId: alt.id,
            color: strokeColor,
            opacity: baseOpacity,
            casingOpacity,
            width,
            casingWidth: leg.isDashed ? 5.5 : 7.5,
            isDashed: Boolean(leg.isDashed),
          },
          geometry: {
            type: 'LineString',
            coordinates: coords,
          },
        });
        nextAltOverlay.push({
          coords,
          color: strokeColor,
          opacity: baseOpacity,
          width,
          isDashed: Boolean(leg.isDashed),
        });
      }

      if (idx < 4) {
        const anchor = this.pickAlternativeLabelAnchor(
          alt,
          referencePoints,
          avoidPoints,
          idx,
        );
        if (anchor) {
          avoidPoints.push(anchor);
          const diff = selected
            ? this.buildDifferenceLabel(alt, selected)
            : this.buildOverviewLabel(alt, fastestSec);
          const wrap = document.createElement('div');
          wrap.className = diff.isFaster
            ? 'umstieg-alt-label umstieg-alt-label--faster'
            : 'umstieg-alt-label';
          const mainSpan = document.createElement('span');
          mainSpan.className = 'umstieg-alt-label-main';
          mainSpan.textContent = diff.primary;
          wrap.appendChild(mainSpan);
          if (diff.secondary) {
            const subSpan = document.createElement('span');
            subSpan.className = 'umstieg-alt-label-sub';
            subSpan.textContent = diff.secondary;
            wrap.appendChild(subSpan);
          }
          wrap.addEventListener('click', (ev) => {
            ev.stopPropagation();
            this.itineraryClicked.emit(alt);
          });
          this.altMarkers.push(
            new maplibregl.Marker({ element: wrap, anchor: 'center' })
              .setLngLat([anchor[1], anchor[0]])
              .addTo(this.map),
          );
        }
      }
    }
    this.overlayAltLines = nextAltOverlay;
    this.setGeoJson(SRC_ALT, { type: 'FeatureCollection', features: altFeatures });

    const routeFeatures: Feature<LineString>[] = [];
    const stopFeatures: Feature<Point>[] = [];
    const transferFeatures: Feature<Point>[] = [];
    const nextRouteOverlay: typeof this.overlayRouteLines = [];
    const nextStopsOverlay: [number, number][] = [];
    const nextTransfersOverlay: [number, number][] = [];

    if (selected) {
      for (let legIdx = 0; legIdx < selected.legs.length; legIdx++) {
        const leg = selected.legs[legIdx];
        if (leg.geometry.length < 2) continue;
        this.legById.set(leg.id, leg);

        const bounds = new maplibregl.LngLatBounds();
        const coords: [number, number][] = [];
        for (const [la, lo] of leg.geometry) {
          coords.push([lo, la]);
          bounds.extend([lo, la]);
        }
        this.legBoundsMap.set(leg.id, bounds);

        const isGoDone =
          goActive &&
          goSnap !== null &&
          (legIdx < goSnap.activeLegIndex || goSnap.phase === 'arrived');
        const isGoCurrent =
          goActive &&
          goSnap !== null &&
          legIdx === goSnap.activeLegIndex &&
          goSnap.phase !== 'arrived';
        const isFocused = focusedLegId === leg.id || isGoCurrent;
        const dimmed =
          isGoDone ||
          (focusedLegId !== null && focusedLegId !== leg.id) ||
          (goActive &&
            !isGoCurrent &&
            !isGoDone &&
            goSnap !== null &&
            legIdx > goSnap.activeLegIndex + 1);
        const strokeColor = isGoDone
          ? dark
            ? '#64748b'
            : '#94a3b8'
          : leg.mode === 'walk'
            ? dark
              ? '#60a5fa'
              : '#2563eb'
            : leg.color;
        const opacity = isGoDone ? 0.36 : dimmed ? 0.55 : 0.98;
        const width = leg.isDashed ? (isFocused ? 5.2 : 4.2) : isFocused ? 8.0 : 6.2;

        routeFeatures.push({
          type: 'Feature',
          properties: {
            legId: leg.id,
            color: strokeColor,
            opacity,
            casingOpacity: isGoDone ? 0.35 : dimmed ? 0.55 : 0.95,
            width,
            casingWidth: leg.isDashed ? 8.5 : isFocused ? 13.5 : 10.5,
            isDashed: Boolean(leg.isDashed),
          },
          geometry: {
            type: 'LineString',
            coordinates: coords,
          },
        });
        nextRouteOverlay.push({
          coords,
          color: strokeColor,
          opacity,
          width,
          isDashed: Boolean(leg.isDashed),
        });

        if (leg.mode !== 'walk' && leg.mode !== 'airport_process' && leg.lineShortName && leg.distanceM >= 1500) {
          const mid = this.polylineMidpoint(leg.geometry);
          const badge = document.createElement('span');
          badge.className = 'umstieg-map-line-badge';
          badge.style.background = strokeColor;
          badge.style.opacity = dimmed ? '0.45' : '1';
          badge.textContent = leg.mode === 'flight' ? `✈ ${leg.lineShortName}` : leg.lineShortName;
          badge.addEventListener('click', (ev) => {
            ev.stopPropagation();
            this.legClicked.emit(leg.id);
          });
          this.routeMarkers.push(
            new maplibregl.Marker({ element: badge, anchor: 'center' })
              .setLngLat([mid[1], mid[0]])
              .addTo(this.map),
          );
        }

        if (leg.mode === 'flight' && leg.flightMeta) {
          const fm = leg.flightMeta;
          if (fm.departureGate && fm.departureGateCoord) {
            const [gLat, gLon] = fm.departureGateCoord;
            const gateEl = document.createElement('span');
            gateEl.className = 'umstieg-map-line-badge';
            gateEl.style.background = '#0f766e';
            gateEl.textContent = `${fm.departureIata} Gate ${fm.departureGate}`;
            gateEl.addEventListener('click', (ev) => {
              ev.stopPropagation();
              this.showPopup(
                [gLon, gLat],
                `<div class="umstieg-map-popup-title">${escapeHtml(fm.departureAirportName)}</div>
                 <div class="umstieg-map-popup-meta">Gate ${escapeHtml(fm.departureGate || '')} (OSM pin) · Dep. ${escapeHtml(fmtTime(leg.from.timeIso))}</div>`,
              );
            });
            this.routeMarkers.push(
              new maplibregl.Marker({ element: gateEl, anchor: 'bottom' })
                .setLngLat([gLon, gLat])
                .addTo(this.map),
            );
          }
          if (fm.arrivalGate && fm.arrivalGateCoord) {
            const [gLat, gLon] = fm.arrivalGateCoord;
            const gateEl = document.createElement('span');
            gateEl.className = 'umstieg-map-line-badge';
            gateEl.style.background = '#0f766e';
            gateEl.textContent = `${fm.arrivalIata} Gate ${fm.arrivalGate}`;
            this.routeMarkers.push(
              new maplibregl.Marker({ element: gateEl, anchor: 'bottom' })
                .setLngLat([gLon, gLat])
                .addTo(this.map),
            );
          }
        }

        for (const stop of leg.intermediateStops) {
          nextStopsOverlay.push([stop.lon, stop.lat]);
          stopFeatures.push({
            type: 'Feature',
            properties: {
              name: stop.name,
              meta: `${fmtTime(stop.timeIso)}${stop.platform ? ' · ' + stop.platform : ''}`,
            },
            geometry: {
              type: 'Point',
              coordinates: [stop.lon, stop.lat],
            },
          });
        }
      }

      for (const xfer of selected.transfers) {
        nextTransfersOverlay.push([xfer.lon, xfer.lat]);
        const plInfo =
          xfer.fromPlatform && xfer.toPlatform
            ? ` (${xfer.fromPlatform} → ${xfer.toPlatform})`
            : '';
        transferFeatures.push({
          type: 'Feature',
          properties: {
            title: `Transfer · ${xfer.stationName}`,
            meta: `${fmtDuration(xfer.durationSec)} wait · ${xfer.walkDistanceM} m walk${plInfo}`,
          },
          geometry: {
            type: 'Point',
            coordinates: [xfer.lon, xfer.lat],
          },
        });
      }

      this.overlayRouteLines = nextRouteOverlay;
      this.overlayStops = nextStopsOverlay;
      this.overlayTransfers = nextTransfersOverlay;
      this.setGeoJson(SRC_ROUTE, { type: 'FeatureCollection', features: routeFeatures });
      this.setGeoJson(SRC_STOPS, { type: 'FeatureCollection', features: stopFeatures });
      this.setGeoJson(SRC_TRANSFERS, {
        type: 'FeatureCollection',
        features: transferFeatures,
      });
      this.drawRouteOverlay();

      if (
        goActive &&
        untracked(() => this.followUser()) &&
        goSnap?.position &&
        !goSnap.farFromRoute
      ) {
        return;
      }

      if (focusedLegId && this.legBoundsMap.has(focusedLegId)) {
        this.fitBoundsWithPanels(this.legBoundsMap.get(focusedLegId)!);
      } else {
        const fitKey = `sel:${selected.id}`;
        if (this.lastFittedKey !== fitKey) {
          this.lastFittedKey = fitKey;
          this.fitItinerariesBounds(
            itineraries.length > 0 ? itineraries : [selected],
          );
        }
      }
    } else {
      this.overlayRouteLines = [];
      this.overlayStops = [];
      this.overlayTransfers = [];
      this.setGeoJson(SRC_ROUTE, EMPTY_FC);
      this.setGeoJson(SRC_STOPS, EMPTY_FC);
      this.setGeoJson(SRC_TRANSFERS, EMPTY_FC);
      this.drawRouteOverlay();
      const fitKey = `all:${itineraries.map((it) => it.id).join(',')}`;
      if (this.lastFittedKey !== fitKey) {
        this.lastFittedKey = fitKey;
        this.fitItinerariesBounds(itineraries);
      }
    }
  }

  private computeMapPadding(forGo3d: boolean): maplibregl.PaddingOptions {
    const collapsed = untracked(() => this.panelCollapsed());
    const mobile = untracked(() => this.isMobilePortrait());
    const tall = untracked(() => this.sheetTall());
    const h = this.map?.getContainer().clientHeight ?? 800;
    const w = this.map?.getContainer().clientWidth ?? 1280;

    if (mobile) {
      const sheetH = collapsed ? 92 : Math.round(h * (tall ? 0.72 : 0.54));
      return {
        top: forGo3d ? 72 : 36,
        right: 24,
        left: 24,
        bottom: Math.max(0, Math.min(h - 220, sheetH)),
      };
    }

    const leftPad = collapsed ? 56 : w >= 720 ? 426 : 56;
    return {
      top: forGo3d ? Math.round(h * 0.24) : 64,
      right: 56,
      left: leftPad,
      bottom: forGo3d ? 56 : 72,
    };
  }

  private fitItinerariesBounds(list: Itinerary[]): void {
    if (!this.map || list.length === 0) return;
    const bounds = new maplibregl.LngLatBounds();
    let hasPoint = false;
    for (const itin of list) {
      for (const leg of itin.legs) {
        for (const [la, lo] of leg.geometry) {
          bounds.extend([lo, la]);
          hasPoint = true;
        }
      }
    }
    if (hasPoint) {
      this.fitBoundsWithPanels(bounds);
    }
  }

  private fitBoundsWithPanels(bounds: maplibregl.LngLatBounds): void {
    if (!this.map) return;
    this.map.setPadding({ top: 0, right: 0, bottom: 0, left: 0 });
    this.map.fitBounds(bounds, {
      padding: this.computeMapPadding(false),
      maxZoom: 15,
      duration: 550,
    });
  }

  private buildDifferenceLabel(
    alt: Itinerary,
    selected: Itinerary,
  ): { primary: string; secondary?: string; isFaster: boolean } {
    const parts: string[] = [];
    const deltaMin = Math.round(
      (alt.totalDurationSec - selected.totalDurationSec) / 60,
    );
    const isFaster = deltaMin < 0;

    if (deltaMin > 0) {
      parts.push(`+${deltaMin} min`);
    } else if (deltaMin < 0) {
      parts.push(`${deltaMin} min`);
    }

    const deltaXfer = alt.transfersCount - selected.transfersCount;
    if (alt.transfersCount === 0 && selected.transfersCount > 0) {
      parts.push('Direct');
    } else if (deltaXfer > 0) {
      parts.push(`+${deltaXfer} ${deltaXfer === 1 ? 'transfer' : 'transfers'}`);
    } else if (deltaXfer < 0) {
      const fewer = Math.abs(deltaXfer);
      parts.push(`${fewer} fewer ${fewer === 1 ? 'transfer' : 'transfers'}`);
    }

    const deltaWalk = alt.totalWalkM - selected.totalWalkM;
    if (parts.length < 2) {
      if (deltaWalk <= -200) {
        parts.push('Less walk');
      } else if (deltaWalk >= 250) {
        parts.push('More walk');
      }
    }

    if (parts.length === 0) {
      const depTime = fmtTime(alt.departureTimeIso);
      if (depTime !== fmtTime(selected.departureTimeIso)) {
        parts.push(`Dep. ${depTime}`);
      } else {
        parts.push(fmtDuration(alt.totalDurationSec));
      }
    }

    const altSummary = this.compactRouteSummary(alt);
    const selSummary = this.compactRouteSummary(selected);
    const secondary =
      altSummary && altSummary !== selSummary ? altSummary : undefined;

    return {
      primary: parts.slice(0, 2).join(' · '),
      secondary,
      isFaster,
    };
  }

  private buildOverviewLabel(
    itinerary: Itinerary,
    fastestSec: number,
  ): { primary: string; secondary?: string; isFaster: boolean } {
    const dur = fmtDuration(itinerary.totalDurationSec);
    const deltaMin = Math.round((itinerary.totalDurationSec - fastestSec) / 60);
    const xferPart =
      itinerary.transfersCount === 0
        ? 'Direct'
        : `${itinerary.transfersCount} ${itinerary.transfersCount === 1 ? 'transfer' : 'transfers'}`;
    const primary = deltaMin <= 0 ? `${dur} · Fastest` : `${dur} · ${xferPart}`;
    const secondary = this.compactRouteSummary(itinerary) || undefined;
    return {
      primary,
      secondary,
      isFaster: deltaMin <= 0,
    };
  }

  private compactRouteSummary(itinerary: Itinerary): string {
    const names = itinerary.legs
      .filter((l) => l.mode !== 'walk')
      .map((l) => l.lineShortName || l.modeLabel);
    if (names.length === 0) return 'Walk';
    return names.slice(0, 2).join(' → ') + (names.length > 2 ? '…' : '');
  }

  private collectItineraryPoints(itinerary: Itinerary): [number, number][] {
    const out: [number, number][] = [];
    for (const leg of itinerary.legs) {
      const geom = leg.geometry;
      const step = Math.max(1, Math.floor(geom.length / 24));
      for (let i = 0; i < geom.length; i += step) {
        out.push(geom[i]);
      }
      if (geom.length > 0) out.push(geom[geom.length - 1]);
    }
    return out;
  }

  private pickAlternativeLabelAnchor(
    alt: Itinerary,
    referencePoints: [number, number][],
    avoidPoints: [number, number][],
    altIndex: number,
  ): [number, number] | null {
    const candidates: [number, number][] = [];
    for (const leg of alt.legs) {
      const g = leg.geometry;
      if (g.length < 2) continue;
      if (leg.mode === 'walk' && alt.legs.some((l) => l.mode !== 'walk')) {
        continue;
      }
      const fractions = [0.25, 0.4, 0.55, 0.7];
      for (const f of fractions) {
        const idx = Math.min(g.length - 1, Math.max(0, Math.floor(g.length * f)));
        candidates.push(g[idx]);
      }
    }
    if (candidates.length === 0) {
      for (const leg of alt.legs) {
        if (leg.geometry.length >= 2) {
          candidates.push(this.polylineMidpoint(leg.geometry));
        }
      }
    }
    if (candidates.length === 0) return null;

    let best: [number, number] = candidates[altIndex % candidates.length];
    let bestScore = -1;
    for (const cand of candidates) {
      const refDist =
        referencePoints.length > 0
          ? this.minSqDist(cand, referencePoints)
          : 0.0001;
      const avoidDist =
        avoidPoints.length > 0 ? this.minSqDist(cand, avoidPoints) : 1;
      const score = Math.min(refDist, 0.02) + Math.min(avoidDist, 0.01) * 0.8;
      if (score > bestScore) {
        bestScore = score;
        best = cand;
      }
    }
    return best;
  }

  private minSqDist(
    pt: [number, number],
    others: [number, number][],
  ): number {
    let min = Number.POSITIVE_INFINITY;
    for (const o of others) {
      const dLat = pt[0] - o[0];
      const dLon = (pt[1] - o[1]) * 0.7;
      const d2 = dLat * dLat + dLon * dLon;
      if (d2 < min) min = d2;
    }
    return min;
  }

  private polylineMidpoint(geometry: [number, number][]): [number, number] {
    if (geometry.length <= 2) {
      return [
        (geometry[0][0] + geometry[geometry.length - 1][0]) / 2,
        (geometry[0][1] + geometry[geometry.length - 1][1]) / 2,
      ];
    }
    let total = 0;
    for (let i = 1; i < geometry.length; i++) {
      total += Math.hypot(
        geometry[i][0] - geometry[i - 1][0],
        geometry[i][1] - geometry[i - 1][1],
      );
    }
    let target = total * 0.5;
    for (let i = 1; i < geometry.length; i++) {
      const seg = Math.hypot(
        geometry[i][0] - geometry[i - 1][0],
        geometry[i][1] - geometry[i - 1][1],
      );
      if (target <= seg && seg > 0) {
        const t = target / seg;
        return [
          geometry[i - 1][0] + (geometry[i][0] - geometry[i - 1][0]) * t,
          geometry[i - 1][1] + (geometry[i][1] - geometry[i - 1][1]) * t,
        ];
      }
      target -= seg;
    }
    return geometry[Math.floor(geometry.length / 2)];
  }

  private buildLegPopup(leg: TripLeg): string {
    const lineLabel = leg.lineShortName
      ? `${leg.lineShortName} (${leg.modeLabel})`
      : leg.modeLabel;
    const head = leg.headsign ? ` → ${leg.headsign}` : '';
    const dist =
      leg.distanceM >= 1000
        ? `${(leg.distanceM / 1000).toFixed(1)} km`
        : `${leg.distanceM} m`;
    return `
      <div class="umstieg-map-popup-title">${escapeHtml(lineLabel)}${escapeHtml(head)}</div>
      <div class="umstieg-map-popup-meta">
        ${escapeHtml(leg.from.name)} (${fmtTime(leg.from.timeIso)}) &rarr; ${escapeHtml(leg.to.name)} (${fmtTime(leg.to.timeIso)})<br/>
        ${fmtDuration(leg.durationSec)} · ${dist}${leg.operator ? ' · ' + escapeHtml(leg.operator) : ''}
      </div>
    `;
  }
}
