import { Injectable, computed, inject, signal } from '@angular/core';
import { HttpClient, HttpParams } from '@angular/common/http';
import { Observable, catchError, map, of } from 'rxjs';
import {
  LocationSuggestion,
  PlaceLocation,
  PublicAppConfig,
  RegionConfig,
  RegionPreset,
  StationLocation,
  StationModeLabel,
} from '../models/location.model';
import { AuthService } from './auth.service';
import { PlatformService } from './platform.service';

interface StationSearchHitDto {
  id: number;
  name: string;
  lat: number;
  lon: number;
  modesMask: number;
  regionId: string;
  timezone: string;
  rank: number;
  distanceM?: number;
}

export function normalizeSearchText(text: string): string {
  return text
    .toLowerCase()
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/ß/g, 'ss')
    .replace(/[^\p{L}\p{N}\s]/gu, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

export function haversineMeters(
  lat1: number,
  lon1: number,
  lat2: number,
  lon2: number,
): number {
  const R = 6371000;
  const p1 = (lat1 * Math.PI) / 180;
  const p2 = (lat2 * Math.PI) / 180;
  const dp = p2 - p1;
  const dl = ((lon2 - lon1) * Math.PI) / 180;
  const a =
    Math.sin(dp / 2) * Math.sin(dp / 2) +
    Math.cos(p1) * Math.cos(p2) * Math.sin(dl / 2) * Math.sin(dl / 2);
  return 2 * R * Math.asin(Math.min(1, Math.sqrt(a)));
}

function decodeModeLabels(mask: number): StationModeLabel[] {
  const labels: StationModeLabel[] = [];
  if (mask & 0b0000_0000_0001_1111) labels.push('Rail');
  if (mask & (1 << 5)) labels.push('Metro');
  if (mask & (1 << 6)) labels.push('Tram');
  if (mask & ((1 << 7) | (1 << 8))) labels.push('Bus');
  if (mask & (1 << 10)) labels.push('Ferry');
  if (mask & ((1 << 11) | (1 << 12))) labels.push('Lift');
  if (mask & (1 << 9)) labels.push('Flex');
  return labels;
}

function bboxContains(
  bbox: [number, number, number, number],
  lat: number,
  lon: number,
): boolean {
  const [minLat, maxLat, minLon, maxLon] = bbox;
  if (lat < minLat || lat > maxLat) return false;
  if (minLon <= maxLon) {
    return lon >= minLon && lon <= maxLon;
  }
  return lon >= minLon || lon <= maxLon;
}

function mapHitToSuggestion(hit: StationSearchHitDto): LocationSuggestion {
  const station: StationLocation = {
    id: hit.id,
    name: hit.name,
    normName: normalizeSearchText(hit.name),
    lat: hit.lat,
    lon: hit.lon,
    modesMask: hit.modesMask,
    modes: decodeModeLabels(hit.modesMask),
    regionId: hit.regionId || '',
    timezone: hit.timezone || '',
    rank: hit.rank,
  };
  return {
    station,
    distanceM: hit.distanceM,
  };
}

@Injectable({ providedIn: 'root' })
export class LocationIndexService {
  private readonly http = inject(HttpClient);
  private readonly platform = inject(PlatformService);
  private readonly auth = inject(AuthService);

  readonly appConfig = signal<PublicAppConfig>({
    regions: [],
    defaultCenter: [20, 0],
    defaultZoom: 2,
  });
  readonly loaded = signal<boolean>(false);

  readonly regions = computed<RegionConfig[]>(() => this.appConfig().regions);

  readonly presets = computed<RegionPreset[]>(() => {
    const out: RegionPreset[] = [];
    for (const r of this.appConfig().regions) {
      for (const p of r.presets ?? []) {
        out.push(p);
      }
    }
    return out;
  });

  readonly regionNamesById = computed<Map<string, string>>(() => {
    const map = new Map<string, string>();
    for (const r of this.appConfig().regions) {
      map.set(r.id, r.name);
    }
    return map;
  });

  constructor() {
    this.loadConfig();
  }

  reloadConfig(): void {
    this.loadConfig();
  }

  private loadConfig(): void {
    this.http
      .get<PublicAppConfig>(this.platform.apiUrl('/api/v1/config'), {
        withCredentials: !this.platform.isNativeApp(),
      })
      .pipe(
        catchError(() =>
          of<PublicAppConfig>({
            regions: [],
            defaultCenter: [20, 0],
            defaultZoom: 2,
          }),
        ),
      )
      .subscribe((cfg) => {
        this.appConfig.set(cfg);
        this.auth.setAuthConfig(cfg.auth);
        this.loaded.set(true);
      });
  }

  regionName(regionId: string): string {
    return this.regionNamesById().get(regionId) ?? regionId;
  }

  regionForCoords(lat: number, lon: number): RegionConfig | null {
    for (const r of this.appConfig().regions) {
      if (bboxContains(r.bbox, lat, lon)) {
        return r;
      }
    }
    return null;
  }

  searchStations(
    rawQuery: string,
    userCoords?: { lat: number; lon: number },
    limit = 9,
  ): Observable<LocationSuggestion[]> {
    let params = new HttpParams()
      .set('q', rawQuery.trim())
      .set('limit', String(limit));
    if (userCoords) {
      params = params
        .set('lat', userCoords.lat.toFixed(5))
        .set('lon', userCoords.lon.toFixed(5));
    }
    return this.http
      .get<StationSearchHitDto[]>(this.platform.apiUrl('/api/v1/stations/search'), {
        params,
        headers: this.auth.authHeaders(),
        withCredentials: !this.platform.isNativeApp(),
      })
      .pipe(
        map((hits) => hits.map(mapHitToSuggestion)),
        catchError(() => of([])),
      );
  }

  findNearestStation(
    lat: number,
    lon: number,
  ): Observable<LocationSuggestion | null> {
    return this.searchStations('', { lat, lon }, 1).pipe(
      map((hits) => hits[0] ?? null),
    );
  }

  searchPlaces(
    rawQuery: string,
    userCoords?: { lat: number; lon: number },
    limit = 6,
  ): Observable<PlaceLocation[]> {
    const q = rawQuery.trim();
    if (q.length < 2) {
      return of([]);
    }
    let params = new HttpParams().set('q', q).set('limit', String(limit));
    if (userCoords) {
      params = params
        .set('lat', userCoords.lat.toFixed(5))
        .set('lon', userCoords.lon.toFixed(5));
    }
    return this.http
      .get<PlaceLocation[]>(this.platform.apiUrl('/api/v1/places/search'), {
        params,
        headers: this.auth.authHeaders(),
        withCredentials: !this.platform.isNativeApp(),
      })
      .pipe(catchError(() => of([])));
  }
}
