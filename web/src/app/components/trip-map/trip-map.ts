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
import * as L from 'leaflet';
import {
  SbbMiniButton,
  SbbMiniButtonGroup,
} from '@sbb-esta/lyne-angular/button';
import { GeolocationState, SelectedPlace } from '../../models/location.model';
import { Itinerary, TripLeg } from '../../models/routing.model';
import { ThemeService } from '../../services/theme.service';

const BASEMAP_URLS = {
  light: {
    base: 'https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Light_Gray_Base/MapServer/tile/{z}/{y}/{x}',
    ref: 'https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Light_Gray_Reference/MapServer/tile/{z}/{y}/{x}',
  },
  dark: {
    base: 'https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Dark_Gray_Base/MapServer/tile/{z}/{y}/{x}',
    ref: 'https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Dark_Gray_Reference/MapServer/tile/{z}/{y}/{x}',
  },
} as const;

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

@Component({
  selector: 'app-trip-map',
  standalone: true,
  imports: [SbbMiniButton, SbbMiniButtonGroup],
  templateUrl: './trip-map.html',
  styleUrl: './trip-map.css',
})
export class TripMapComponent implements AfterViewInit, OnDestroy {
  private readonly theme = inject(ThemeService);
  private readonly mapContainer =
    viewChild.required<ElementRef<HTMLDivElement>>('mapContainer');

  readonly origin = input<SelectedPlace | null>(null);
  readonly destination = input<SelectedPlace | null>(null);
  readonly geoState = input<GeolocationState>({ status: 'idle' });
  readonly selectedItinerary = input<Itinerary | null>(null);
  readonly focusedLegId = input<string | null>(null);
  readonly panelCollapsed = input<boolean>(false);
  readonly isMobilePortrait = input<boolean>(false);
  readonly sheetTall = input<boolean>(false);

  readonly legClicked = output<string>();
  readonly locateClicked = output<void>();

  private map: L.Map | null = null;
  private baseTileLayer: L.TileLayer | null = null;
  private refTileLayer: L.TileLayer | null = null;
  private gpsLayer: L.LayerGroup | null = null;
  private endpointLayer: L.LayerGroup | null = null;
  private routeLayer: L.LayerGroup | null = null;
  private legPolylines = new Map<string, L.Polyline>();
  private lastFittedItineraryId: string | null = null;

  constructor() {
    effect(() => {
      const dark = this.theme.isDark();
      this.applyBasemapTheme(dark);

      untracked(() => {
        this.renderItinerary(this.selectedItinerary(), this.focusedLegId());
      });
    });

    effect(() => {
      const geo = this.geoState();
      this.renderGps(geo);
    });

    effect(() => {
      const orig = this.origin();
      const dest = this.destination();
      const itin = this.selectedItinerary();
      this.renderEndpoints(orig, dest, itin);
    });

    effect(() => {
      const itin = this.selectedItinerary();
      const focusId = this.focusedLegId();
      this.renderItinerary(itin, focusId);
    });
  }

  ngAfterViewInit(): void {
    const el = this.mapContainer().nativeElement;
    this.map = L.map(el, {
      center: [46.8182, 8.2275],
      zoom: 8,
      zoomControl: false,
      attributionControl: true,
    });

    this.applyBasemapTheme(this.theme.isDark());

    this.gpsLayer = L.layerGroup().addTo(this.map);
    this.routeLayer = L.layerGroup().addTo(this.map);
    this.endpointLayer = L.layerGroup().addTo(this.map);

    this.renderGps(this.geoState());
    this.renderEndpoints(
      this.origin(),
      this.destination(),
      this.selectedItinerary(),
    );
    this.renderItinerary(this.selectedItinerary(), this.focusedLegId());
  }

  private applyBasemapTheme(isDark: boolean): void {
    if (!this.map) return;
    const urls = isDark ? BASEMAP_URLS.dark : BASEMAP_URLS.light;
    if (this.baseTileLayer) {
      this.map.removeLayer(this.baseTileLayer);
    }
    if (this.refTileLayer) {
      this.map.removeLayer(this.refTileLayer);
    }

    this.baseTileLayer = L.tileLayer(urls.base, {
      attribution: 'Tiles &copy; Esri &mdash; Esri, HERE, Garmin, OpenStreetMap',
      maxNativeZoom: 16,
      maxZoom: 19,
      zIndex: 1,
    }).addTo(this.map);

    this.refTileLayer = L.tileLayer(urls.ref, {
      maxNativeZoom: 16,
      maxZoom: 19,
      opacity: isDark ? 0.85 : 0.78,
      zIndex: 2,
    }).addTo(this.map);
  }

  ngOnDestroy(): void {
    this.map?.remove();
    this.map = null;
  }

  zoomIn(): void {
    this.map?.zoomIn();
  }

  zoomOut(): void {
    this.map?.zoomOut();
  }

  centerOnUser(): void {
    const g = this.geoState();
    if (g.status === 'granted' && g.lat !== undefined && g.lon !== undefined) {
      this.map?.flyTo([g.lat, g.lon], 13, { duration: 0.7 });
    } else {
      this.locateClicked.emit();
    }
  }

  fitCurrentRoute(): void {
    const itin = this.selectedItinerary();
    if (itin) {
      this.fitItineraryBounds(itin);
      return;
    }
    const o = this.origin();
    const d = this.destination();
    if (o && d && this.map) {
      const bounds = L.latLngBounds([
        [o.lat, o.lon],
        [d.lat, d.lon],
      ]);
      this.fitBoundsWithPanels(bounds);
    }
  }

  private renderGps(geo: GeolocationState): void {
    if (!this.map || !this.gpsLayer) return;
    this.gpsLayer.clearLayers();
    if (
      geo.status !== 'granted' ||
      geo.lat === undefined ||
      geo.lon === undefined
    ) {
      return;
    }

    const accuracy = Math.min(geo.accuracyM ?? 80, 1200);
    L.circle([geo.lat, geo.lon], {
      radius: accuracy,
      color: '#2563eb',
      weight: 1,
      opacity: 0.35,
      fillColor: '#2563eb',
      fillOpacity: 0.1,
      interactive: false,
    }).addTo(this.gpsLayer);

    const icon = L.divIcon({
      className: '',
      html: '<div class="umstieg-marker-gps"></div>',
      iconSize: [18, 18],
      iconAnchor: [9, 9],
    });

    L.marker([geo.lat, geo.lon], { icon, zIndexOffset: 900 })
      .bindPopup(
        `<div class="umstieg-map-popup-title">Your Location</div>
         <div class="umstieg-map-popup-meta">${geo.lat.toFixed(5)}, ${geo.lon.toFixed(5)}</div>`,
      )
      .addTo(this.gpsLayer);

    const shouldFly = untracked(
      () => !this.destination() && !this.selectedItinerary(),
    );
    if (shouldFly) {
      const inSwitzRegion =
        geo.lat >= 45.4 && geo.lat <= 48.2 && geo.lon >= 5.5 && geo.lon <= 11.0;
      const inMontrealRegion =
        geo.lat >= 44.9 && geo.lat <= 46.2 && geo.lon >= -74.6 && geo.lon <= -72.8;
      if (inSwitzRegion || inMontrealRegion) {
        this.map.flyTo([geo.lat, geo.lon], 12, { duration: 0.8 });
      }
    }
  }

  private renderEndpoints(
    origin: SelectedPlace | null,
    destination: SelectedPlace | null,
    itinerary: Itinerary | null,
  ): void {
    if (!this.map || !this.endpointLayer) return;
    this.endpointLayer.clearLayers();

    if (origin) {
      const icon = L.divIcon({
        className: '',
        html: '<div class="umstieg-marker-pin umstieg-marker-pin--origin">A</div>',
        iconSize: [28, 28],
        iconAnchor: [14, 14],
      });
      L.marker([origin.lat, origin.lon], { icon, zIndexOffset: 1000 })
        .bindPopup(
          `<div class="umstieg-map-popup-title">${escapeHtml(origin.label)}</div>
           <div class="umstieg-map-popup-meta">Origin · ${escapeHtml(origin.subtitle)}</div>`,
        )
        .addTo(this.endpointLayer);
    }

    if (destination) {
      const icon = L.divIcon({
        className: '',
        html: '<div class="umstieg-marker-pin umstieg-marker-pin--dest">B</div>',
        iconSize: [28, 28],
        iconAnchor: [14, 14],
      });
      L.marker([destination.lat, destination.lon], { icon, zIndexOffset: 1000 })
        .bindPopup(
          `<div class="umstieg-map-popup-title">${escapeHtml(destination.label)}</div>
           <div class="umstieg-map-popup-meta">Destination · ${escapeHtml(destination.subtitle)}</div>`,
        )
        .addTo(this.endpointLayer);
    }

    if (!itinerary) {
      if (origin && destination) {
        const bounds = L.latLngBounds([
          [origin.lat, origin.lon],
          [destination.lat, destination.lon],
        ]);
        this.fitBoundsWithPanels(bounds);
      } else if (origin && origin.kind !== 'current_location') {
        this.map.flyTo([origin.lat, origin.lon], 13, { duration: 0.65 });
      } else if (destination) {
        this.map.flyTo([destination.lat, destination.lon], 13, { duration: 0.65 });
      }
    }
  }

  private renderItinerary(
    itinerary: Itinerary | null,
    focusedLegId: string | null,
  ): void {
    if (!this.map || !this.routeLayer) return;
    this.routeLayer.clearLayers();
    this.legPolylines.clear();

    if (!itinerary) {
      this.lastFittedItineraryId = null;
      return;
    }

    const dark = this.theme.isDark();
    const casingColor = dark ? '#181b20' : '#ffffff';

    for (const leg of itinerary.legs) {
      if (leg.geometry.length < 2) continue;
      const isFocused = focusedLegId === leg.id;
      const dimmed = focusedLegId !== null && !isFocused;
      const strokeColor =
        leg.mode === 'walk' && dark ? '#cbd5e1' : leg.color;

      L.polyline(leg.geometry, {
        color: casingColor,
        weight: leg.isDashed ? 6 : isFocused ? 11 : 8,
        opacity: dimmed ? 0.45 : 0.95,
        lineCap: 'round',
        lineJoin: 'round',
        interactive: false,
      }).addTo(this.routeLayer);

      const line = L.polyline(leg.geometry, {
        color: strokeColor,
        weight: leg.isDashed ? (isFocused ? 4.5 : 3.5) : isFocused ? 7 : 5,
        opacity: dimmed ? 0.35 : 0.96,
        dashArray: leg.isDashed ? '6 8' : undefined,
        lineCap: 'round',
        lineJoin: 'round',
      })
        .bindPopup(this.buildLegPopup(leg))
        .on('click', () => this.legClicked.emit(leg.id))
        .addTo(this.routeLayer);

      this.legPolylines.set(leg.id, line);

      if (leg.mode !== 'walk' && leg.lineShortName && leg.distanceM >= 1500) {
        const mid = this.polylineMidpoint(leg.geometry);
        const badgeIcon = L.divIcon({
          className: 'umstieg-map-line-badge-wrap',
          html: `<span class="umstieg-map-line-badge" style="background:${escapeHtml(strokeColor)};opacity:${dimmed ? '0.4' : '1'}">${escapeHtml(leg.lineShortName)}</span>`,
          iconSize: [0, 0],
          iconAnchor: [0, 0],
        });
        L.marker(mid, { icon: badgeIcon, zIndexOffset: 650 })
          .on('click', () => this.legClicked.emit(leg.id))
          .addTo(this.routeLayer);
      }

      for (const stop of leg.intermediateStops) {
        const stopIcon = L.divIcon({
          className: '',
          html: '<div class="umstieg-marker-stop"></div>',
          iconSize: [9, 9],
          iconAnchor: [4.5, 4.5],
        });
        L.marker([stop.lat, stop.lon], { icon: stopIcon, zIndexOffset: 400 })
          .bindPopup(
            `<div class="umstieg-map-popup-title">${escapeHtml(stop.name)}</div>
             <div class="umstieg-map-popup-meta">${fmtTime(stop.timeIso)}${stop.platform ? ' · ' + escapeHtml(stop.platform) : ''}</div>`,
          )
          .addTo(this.routeLayer);
      }
    }

    for (const xfer of itinerary.transfers) {
      const xferIcon = L.divIcon({
        className: '',
        html: '<div class="umstieg-marker-transfer"></div>',
        iconSize: [15, 15],
        iconAnchor: [7.5, 7.5],
      });
      L.marker([xfer.lat, xfer.lon], { icon: xferIcon, zIndexOffset: 750 })
        .bindPopup(
          `<div class="umstieg-map-popup-title">Transfer · ${escapeHtml(xfer.stationName)}</div>
           <div class="umstieg-map-popup-meta">${fmtDuration(xfer.durationSec)} wait · ${xfer.walkDistanceM} m walk${
             xfer.fromPlatform && xfer.toPlatform
               ? ` (${escapeHtml(xfer.fromPlatform)} &rarr; ${escapeHtml(xfer.toPlatform)})`
               : ''
           }</div>`,
        )
        .addTo(this.routeLayer);
    }

    if (focusedLegId && this.legPolylines.has(focusedLegId)) {
      const bounds = this.legPolylines.get(focusedLegId)!.getBounds();
      this.fitBoundsWithPanels(bounds);
    } else if (this.lastFittedItineraryId !== itinerary.id) {
      this.lastFittedItineraryId = itinerary.id;
      this.fitItineraryBounds(itinerary);
    }
  }

  private fitItineraryBounds(itinerary: Itinerary): void {
    const allPoints: [number, number][] = [];
    for (const leg of itinerary.legs) {
      allPoints.push(...leg.geometry);
    }
    if (allPoints.length >= 2) {
      this.fitBoundsWithPanels(L.latLngBounds(allPoints));
    }
  }

  @HostListener('window:resize')
  onWindowResize(): void {
    this.map?.invalidateSize();
  }

  private fitBoundsWithPanels(bounds: L.LatLngBounds): void {
    if (!this.map || !bounds.isValid()) return;
    const w = window.innerWidth;
    const h = window.innerHeight;
    const collapsed = this.panelCollapsed();

    if (this.isMobilePortrait() || (w < 640 && h > 500)) {
      const bottomPad = collapsed
        ? 92
        : Math.min(Math.round(h * 0.59), Math.max(120, h - 150));
      this.map.fitBounds(bounds, {
        paddingTopLeft: [24, 56],
        paddingBottomRight: [24, bottomPad],
        maxZoom: 15,
        animate: true,
      });
      return;
    }

    if (h <= 500) {
      const leftPad = collapsed ? 32 : 334;
      this.map.fitBounds(bounds, {
        paddingTopLeft: [leftPad, 24],
        paddingBottomRight: [44, 24],
        maxZoom: 15,
        animate: true,
      });
      return;
    }

    if (w < 1024) {
      const leftPad = collapsed ? 44 : 368;
      this.map.fitBounds(bounds, {
        paddingTopLeft: [leftPad, 44],
        paddingBottomRight: [48, 44],
        maxZoom: 15,
        animate: true,
      });
      return;
    }

    const leftPad = collapsed ? 56 : 436;
    this.map.fitBounds(bounds, {
      paddingTopLeft: [leftPad, 56],
      paddingBottomRight: [64, 56],
      maxZoom: 15,
      animate: true,
    });
  }

  private polylineMidpoint(points: [number, number][]): [number, number] {
    if (points.length === 1) return points[0];
    let total = 0;
    for (let i = 1; i < points.length; i++) {
      const dLat = points[i][0] - points[i - 1][0];
      const dLon = points[i][1] - points[i - 1][1];
      total += Math.hypot(dLat, dLon);
    }
    const half = total / 2;
    let acc = 0;
    for (let i = 1; i < points.length; i++) {
      const seg = Math.hypot(
        points[i][0] - points[i - 1][0],
        points[i][1] - points[i - 1][1],
      );
      if (acc + seg >= half && seg > 0) {
        const t = (half - acc) / seg;
        return [
          points[i - 1][0] + (points[i][0] - points[i - 1][0]) * t,
          points[i - 1][1] + (points[i][1] - points[i - 1][1]) * t,
        ];
      }
      acc += seg;
    }
    return points[Math.floor(points.length / 2)];
  }

  private buildLegPopup(leg: TripLeg): string {
    const title = leg.lineShortName
      ? `${leg.lineShortName} · ${leg.modeLabel}`
      : leg.modeLabel;
    return `<div class="umstieg-map-popup-title">${escapeHtml(title)}</div>
      <div class="umstieg-map-popup-meta">${escapeHtml(leg.from.name)} (${fmtTime(leg.from.timeIso)}) &rarr; ${escapeHtml(leg.to.name)} (${fmtTime(leg.to.timeIso)})<br/>${fmtDuration(leg.durationSec)} · ${(leg.distanceM / 1000).toFixed(1)} km</div>`;
  }
}
