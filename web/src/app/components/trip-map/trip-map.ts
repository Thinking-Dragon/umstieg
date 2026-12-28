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
  readonly itineraries = input<Itinerary[]>([]);
  readonly selectedItinerary = input<Itinerary | null>(null);
  readonly focusedLegId = input<string | null>(null);
  readonly panelCollapsed = input<boolean>(false);
  readonly isMobilePortrait = input<boolean>(false);
  readonly sheetTall = input<boolean>(false);

  readonly legClicked = output<string>();
  readonly itineraryClicked = output<Itinerary>();
  readonly locateClicked = output<void>();

  private map: L.Map | null = null;
  private baseTileLayer: L.TileLayer | null = null;
  private refTileLayer: L.TileLayer | null = null;
  private gpsLayer: L.LayerGroup | null = null;
  private altRouteLayer: L.LayerGroup | null = null;
  private routeLayer: L.LayerGroup | null = null;
  private endpointLayer: L.LayerGroup | null = null;
  private legPolylines = new Map<string, L.Polyline>();
  private lastFittedKey: string | null = null;

  constructor() {
    effect(() => {
      const dark = this.theme.isDark();
      this.applyBasemapTheme(dark);

      untracked(() => {
        this.renderRoutes(
          this.itineraries(),
          this.selectedItinerary(),
          this.focusedLegId(),
        );
      });
    });

    effect(() => {
      const geo = this.geoState();
      this.renderGps(geo);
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
      this.renderRoutes(all, itin, focusId);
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
    this.altRouteLayer = L.layerGroup().addTo(this.map);
    this.routeLayer = L.layerGroup().addTo(this.map);
    this.endpointLayer = L.layerGroup().addTo(this.map);

    this.renderGps(this.geoState());
    this.renderEndpoints(
      this.origin(),
      this.destination(),
      this.itineraries().length > 0 || this.selectedItinerary() !== null,
    );
    this.renderRoutes(
      this.itineraries(),
      this.selectedItinerary(),
      this.focusedLegId(),
    );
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
      () =>
        !this.destination() &&
        !this.selectedItinerary() &&
        this.itineraries().length === 0,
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
    hasRoutes: boolean,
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

    if (!hasRoutes) {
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

  private renderRoutes(
    itineraries: Itinerary[],
    selected: Itinerary | null,
    focusedLegId: string | null,
  ): void {
    if (!this.map || !this.routeLayer || !this.altRouteLayer) return;
    this.altRouteLayer.clearLayers();
    this.routeLayer.clearLayers();
    this.legPolylines.clear();

    if (itineraries.length === 0 && !selected) {
      this.lastFittedKey = null;
      return;
    }

    const dark = this.theme.isDark();
    const casingColor = dark ? '#181b20' : '#ffffff';

    const alternatives = itineraries.filter(
      (it) => !selected || it.id !== selected.id,
    );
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
      const altLines: L.Polyline[] = [];
      const baseOpacity = selected ? (dark ? 0.42 : 0.36) : dark ? 0.52 : 0.46;
      const casingOpacity = selected ? 0.42 : 0.58;

      for (const leg of alt.legs) {
        if (leg.geometry.length < 2) continue;
        const strokeColor =
          leg.mode === 'walk' && dark ? '#94a3b8' : leg.color;

        L.polyline(leg.geometry, {
          color: casingColor,
          weight: leg.isDashed ? 5 : 7,
          opacity: casingOpacity,
          lineCap: 'round',
          lineJoin: 'round',
          interactive: false,
        }).addTo(this.altRouteLayer);

        const line = L.polyline(leg.geometry, {
          color: strokeColor,
          weight: leg.isDashed ? 2.75 : 4.25,
          opacity: baseOpacity,
          dashArray: leg.isDashed ? '5 7' : undefined,
          lineCap: 'round',
          lineJoin: 'round',
        })
          .on('click', () => this.itineraryClicked.emit(alt))
          .on('mouseover', () => {
            for (const pl of altLines) {
              pl.setStyle({ opacity: Math.min(0.85, baseOpacity + 0.32) });
            }
          })
          .on('mouseout', () => {
            for (const pl of altLines) {
              pl.setStyle({ opacity: baseOpacity });
            }
          })
          .addTo(this.altRouteLayer);

        altLines.push(line);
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
          const cls = diff.isFaster
            ? 'umstieg-alt-label umstieg-alt-label--faster'
            : 'umstieg-alt-label';
          const subHtml = diff.secondary
            ? `<span class="umstieg-alt-label-sub">${escapeHtml(diff.secondary)}</span>`
            : '';
          const icon = L.divIcon({
            className: 'umstieg-alt-label-wrap',
            html: `<div class="${cls}"><span class="umstieg-alt-label-main">${escapeHtml(diff.primary)}</span>${subHtml}</div>`,
            iconSize: [0, 0],
            iconAnchor: [0, 0],
          });
          L.marker(anchor, { icon, zIndexOffset: 560 })
            .on('click', () => this.itineraryClicked.emit(alt))
            .addTo(this.altRouteLayer);
        }
      }
    }

    if (selected) {
      for (const leg of selected.legs) {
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

      for (const xfer of selected.transfers) {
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
      } else {
        const fitKey = `sel:${selected.id}`;
        if (this.lastFittedKey !== fitKey) {
          this.lastFittedKey = fitKey;
          this.fitItinerariesBounds(itineraries.length > 0 ? itineraries : [selected]);
        }
      }
    } else {
      const fitKey = `all:${itineraries.map((it) => it.id).join(',')}`;
      if (this.lastFittedKey !== fitKey) {
        this.lastFittedKey = fitKey;
        this.fitItinerariesBounds(itineraries);
      }
    }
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
    const extra: string[] = [dur];
    const deltaMin = Math.round((itinerary.totalDurationSec - fastestSec) / 60);
    if (itinerary.transfersCount === 0) {
      extra.push('Direct');
    } else if (deltaMin === 0) {
      extra.push('Fastest');
    } else {
      extra.push(
        `${itinerary.transfersCount} ${itinerary.transfersCount === 1 ? 'transfer' : 'transfers'}`,
      );
    }
    return {
      primary: extra.join(' · '),
      secondary: this.compactRouteSummary(itinerary) || undefined,
      isFaster: deltaMin === 0,
    };
  }

  private compactRouteSummary(itinerary: Itinerary): string {
    const lines = itinerary.legs
      .filter((l) => l.mode !== 'walk')
      .map((l) => l.lineShortName || l.modeLabel)
      .filter(Boolean);
    if (lines.length === 0) return 'Walk';
    return lines.slice(0, 2).join(' › ');
  }

  private collectItineraryPoints(itinerary: Itinerary): [number, number][] {
    const pts: [number, number][] = [];
    for (const leg of itinerary.legs) {
      for (const p of leg.geometry) {
        pts.push(p);
      }
    }
    return pts;
  }

  private pickAlternativeLabelAnchor(
    alt: Itinerary,
    refPoints: [number, number][],
    avoidPoints: [number, number][],
    altIndex: number,
  ): [number, number] | null {
    const transitPts: [number, number][] = [];
    const candidates: [number, number][] = [];
    for (const leg of alt.legs) {
      if (leg.mode !== 'walk' && leg.geometry.length >= 2) {
        transitPts.push(...leg.geometry);
        candidates.push(this.pointAtFraction(leg.geometry, 0.35));
        candidates.push(this.pointAtFraction(leg.geometry, 0.5));
        candidates.push(this.pointAtFraction(leg.geometry, 0.65));
      }
    }
    const pts = transitPts.length >= 2 ? transitPts : this.collectItineraryPoints(alt);
    if (pts.length === 0) return null;
    if (pts.length === 1) return pts[0];

    const fractions = [0.2, 0.28, 0.36, 0.44, 0.56, 0.64, 0.72, 0.8];
    for (const f of fractions) {
      candidates.push(this.pointAtFraction(pts, f));
    }

    let bestPt = candidates[altIndex % candidates.length];
    let bestScore = -1;

    for (const cand of candidates) {
      let minRefDist = refPoints.length > 0 ? Number.POSITIVE_INFINITY : 0.01;
      const step = Math.max(1, Math.floor(refPoints.length / 80));
      for (let i = 0; i < refPoints.length; i += step) {
        const d = Math.hypot(cand[0] - refPoints[i][0], cand[1] - refPoints[i][1]);
        if (d < minRefDist) minRefDist = d;
      }

      let minAvoidDist = avoidPoints.length > 0 ? Number.POSITIVE_INFINITY : 0.03;
      for (const ap of avoidPoints) {
        const d = Math.hypot(cand[0] - ap[0], cand[1] - ap[1]);
        if (d < minAvoidDist) minAvoidDist = d;
      }

      const score = minRefDist * 2.5 + Math.min(minAvoidDist, 0.04) * 3.0;
      if (score > bestScore) {
        bestScore = score;
        bestPt = cand;
      }
    }

    return bestPt;
  }

  private pointAtFraction(
    points: [number, number][],
    fraction: number,
  ): [number, number] {
    if (points.length === 1) return points[0];
    let total = 0;
    for (let i = 1; i < points.length; i++) {
      total += Math.hypot(
        points[i][0] - points[i - 1][0],
        points[i][1] - points[i - 1][1],
      );
    }
    const target = total * fraction;
    let acc = 0;
    for (let i = 1; i < points.length; i++) {
      const seg = Math.hypot(
        points[i][0] - points[i - 1][0],
        points[i][1] - points[i - 1][1],
      );
      if (acc + seg >= target && seg > 0) {
        const t = (target - acc) / seg;
        return [
          points[i - 1][0] + (points[i][0] - points[i - 1][0]) * t,
          points[i - 1][1] + (points[i][1] - points[i - 1][1]) * t,
        ];
      }
      acc += seg;
    }
    return points[Math.floor(points.length * fraction)];
  }

  private fitItinerariesBounds(itineraries: Itinerary[]): void {
    const allPoints: [number, number][] = [];
    for (const itinerary of itineraries) {
      for (const leg of itinerary.legs) {
        allPoints.push(...leg.geometry);
      }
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
    return this.pointAtFraction(points, 0.5);
  }

  private buildLegPopup(leg: TripLeg): string {
    const title = leg.lineShortName
      ? `${leg.lineShortName} · ${leg.modeLabel}`
      : leg.modeLabel;
    return `<div class="umstieg-map-popup-title">${escapeHtml(title)}</div>
      <div class="umstieg-map-popup-meta">${escapeHtml(leg.from.name)} (${fmtTime(leg.from.timeIso)}) &rarr; ${escapeHtml(leg.to.name)} (${fmtTime(leg.to.timeIso)})<br/>${fmtDuration(leg.durationSec)} · ${(leg.distanceM / 1000).toFixed(1)} km</div>`;
  }
}
