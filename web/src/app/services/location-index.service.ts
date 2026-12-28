import { Injectable, inject, signal } from '@angular/core';
import { HttpClient, HttpParams } from '@angular/common/http';
import { Observable, catchError, of } from 'rxjs';
import {
  LocationSuggestion,
  PlaceLocation,
  StationLocation,
  StationModeLabel,
} from '../models/location.model';

interface RawLocationsPayload {
  version: number;
  count: number;
  fields: string[];

  stations: [number, string, number, number, number, number, string, number][];
}

export function normalizeSearchText(text: string): string {
  return text
    .toLowerCase()
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/ß/g, 'ss')
    .replace(/[^a-z0-9\s]/g, ' ')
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

@Injectable({ providedIn: 'root' })
export class LocationIndexService {
  private readonly http = inject(HttpClient);

  private stations: StationLocation[] = [];
  private majorRailHubs: StationLocation[] = [];

  readonly loading = signal<boolean>(true);
  readonly loaded = signal<boolean>(false);
  readonly totalCount = signal<number>(0);
  readonly loadError = signal<string | null>(null);

  constructor() {
    this.loadIndex();
  }

  private loadIndex(): void {
    this.http
      .get<RawLocationsPayload>('/api/v1/stations/catalog')
      .pipe(
        catchError(() =>
          this.http.get<RawLocationsPayload>('/data/locations.json'),
        ),
      )
      .subscribe({
        next: (payload) => {
          const list: StationLocation[] = new Array(payload.stations.length);
          const hubs: StationLocation[] = [];
          for (let i = 0; i < payload.stations.length; i++) {
            const [id, name, lat, lon, modesMask, inChNum, didok, rank] =
              payload.stations[i];
            const modes = decodeModeLabels(modesMask);
            const st: StationLocation = {
              id,
              name,
              normName: normalizeSearchText(name),
              lat,
              lon,
              modesMask,
              modes,
              inCh: inChNum === 1,
              didok,
              rank,
            };
            list[i] = st;

            if (rank >= 18 && (modesMask & 0b0011_1111) !== 0) {
              hubs.push(st);
            }
          }
          this.stations = list;
          this.majorRailHubs = hubs;
          this.totalCount.set(list.length);
          this.loaded.set(true);
          this.loading.set(false);
        },
        error: (err) => {
          console.error('Failed to load clean station index:', err);
          this.loadError.set('Unable to load station catalog.');
          this.loading.set(false);
        },
      });
  }

  search(
    rawQuery: string,
    userCoords?: { lat: number; lon: number },
    limit = 10,
  ): LocationSuggestion[] {
    if (!this.stations.length) {
      return [];
    }

    const q = normalizeSearchText(rawQuery);
    if (!q) {

      if (userCoords) {
        const nearby = this.findNearestStations(
          userCoords.lat,
          userCoords.lon,
          25000,
          limit,
        );
        if (nearby.length > 0) {
          return nearby;
        }
      }
      return this.stations
        .slice(0, limit)
        .map((station) => ({
          station,
          distanceM: userCoords
            ? Math.round(
                haversineMeters(
                  userCoords.lat,
                  userCoords.lon,
                  station.lat,
                  station.lon,
                ),
              )
            : undefined,
        }));
    }

    const tokens = q.split(' ').filter(Boolean);
    const scored: { station: StationLocation; score: number; dist?: number }[] =
      [];

    for (let i = 0; i < this.stations.length; i++) {
      const st = this.stations[i];
      const norm = st.normName;

      const didokMatch = st.didok && st.didok.startsWith(q);
      let matchScore = 0;

      if (didokMatch) {
        matchScore = 1200;
      } else if (norm === q) {
        matchScore = st.rank >= 20 ? 1500 : 1120;
      } else if (norm.startsWith(q)) {
        matchScore = 1000;
      } else if (tokens.length === 1) {
        const pos = norm.indexOf(q);
        if (pos === -1) continue;

        matchScore = norm[pos - 1] === ' ' ? 760 : 520;
      } else {
        let allMatched = true;
        let boundaryHits = 0;
        for (const tok of tokens) {
          const pos = norm.indexOf(tok);
          if (pos === -1) {
            allMatched = false;
            break;
          }
          if (pos === 0 || norm[pos - 1] === ' ') boundaryHits++;
        }
        if (!allMatched) continue;
        matchScore = 620 + boundaryHits * 90;
      }

      const railBoost = (st.modesMask & 0b0011_1111) !== 0 ? 140 : 0;
      const rankBoost = Math.min(340, Math.log1p(st.rank) * 50);

      let dist: number | undefined;
      let proxBoost = 0;
      if (userCoords) {
        dist = haversineMeters(
          userCoords.lat,
          userCoords.lon,
          st.lat,
          st.lon,
        );
        if (dist < 15000) {
          proxBoost = (1 - dist / 15000) * 80;
        }
      }

      scored.push({
        station: st,
        score: matchScore + railBoost + rankBoost + proxBoost,
        dist,
      });
    }

    scored.sort((a, b) => b.score - a.score);
    return scored.slice(0, limit).map((item) => ({
      station: item.station,
      distanceM:
        item.dist !== undefined ? Math.round(item.dist) : undefined,
    }));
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
      .get<PlaceLocation[]>('/api/v1/places/search', { params })
      .pipe(catchError(() => of([])));
  }

  findNearestStation(
    lat: number,
    lon: number,
    maxDistM = 50000,
    preferRail = false,
  ): LocationSuggestion | null {
    const pool = preferRail && this.majorRailHubs.length ? this.majorRailHubs : this.stations;
    let best: StationLocation | null = null;
    let bestDist = maxDistM;

    for (let i = 0; i < pool.length; i++) {
      const st = pool[i];

      if (Math.abs(st.lat - lat) > 0.6 || Math.abs(st.lon - lon) > 0.8) {
        continue;
      }
      const d = haversineMeters(lat, lon, st.lat, st.lon);
      if (d < bestDist) {
        bestDist = d;
        best = st;
      }
    }

    return best ? { station: best, distanceM: Math.round(bestDist) } : null;
  }

  findNearestStations(
    lat: number,
    lon: number,
    maxDistM = 25000,
    limit = 8,
  ): LocationSuggestion[] {
    const hits: { station: StationLocation; distanceM: number }[] = [];
    for (let i = 0; i < this.stations.length; i++) {
      const st = this.stations[i];
      if (Math.abs(st.lat - lat) > 0.3 || Math.abs(st.lon - lon) > 0.4) {
        continue;
      }
      const d = haversineMeters(lat, lon, st.lat, st.lon);
      if (d <= maxDistM) {
        hits.push({ station: st, distanceM: Math.round(d) });
      }
    }
    hits.sort((a, b) => a.distanceM - b.distanceM);
    return hits.slice(0, limit);
  }

  findCorridorHubs(
    oLat: number,
    oLon: number,
    dLat: number,
    dLon: number,
    limit = 6,
  ): StationLocation[] {
    const directDist = haversineMeters(oLat, oLon, dLat, dLon);
    if (directDist < 1200) return [];

    const pool = directDist > 12000 ? this.majorRailHubs : this.stations;
    const candidates: { st: StationLocation; progress: number; score: number }[] =
      [];

    const vLat = dLat - oLat;
    const vLon = dLon - oLon;
    const vLenSq = vLat * vLat + vLon * vLon || 1e-9;

    for (let i = 0; i < pool.length; i++) {
      const st = pool[i];
      const distO = haversineMeters(oLat, oLon, st.lat, st.lon);
      const distD = haversineMeters(dLat, dLon, st.lat, st.lon);

      if (distO < Math.min(800, directDist * 0.12)) continue;
      if (distD < Math.min(800, directDist * 0.12)) continue;

      const detour = (distO + distD) / directDist;
      if (detour > 1.28) continue;

      const progress =
        ((st.lat - oLat) * vLat + (st.lon - oLon) * vLon) / vLenSq;
      if (progress < 0.14 || progress > 0.86) continue;

      const hubWeight = Math.log1p(st.rank) * 35;
      const corridorFit = (1.3 - detour) * 260;
      candidates.push({ st, progress, score: hubWeight + corridorFit });
    }

    candidates.sort((a, b) => b.score - a.score);

    const chosen: { st: StationLocation; progress: number }[] = [];
    for (const c of candidates) {
      if (chosen.length >= limit) break;
      const tooClose = chosen.some(
        (existing) =>
          Math.abs(existing.progress - c.progress) < 0.12 ||
          haversineMeters(existing.st.lat, existing.st.lon, c.st.lat, c.st.lon) <
            Math.min(4000, directDist * 0.15),
      );
      if (!tooClose) {
        chosen.push({ st: c.st, progress: c.progress });
      }
    }

    chosen.sort((a, b) => a.progress - b.progress);
    return chosen.map((c) => c.st);
  }
}
