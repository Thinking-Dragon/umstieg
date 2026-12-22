import { Injectable, inject } from '@angular/core';
import { HttpClient } from '@angular/common/http';
import { Observable, catchError, delay, of } from 'rxjs';
import {
  Itinerary,
  LEG_MODE_STYLE,
  LegMode,
  RouteQueryRequest,
  RouteQueryResponse,
  RouteStopPoint,
  TransferSegment,
  TripLeg,
} from '../models/routing.model';
import {
  LocationIndexService,
  haversineMeters,
} from './location-index.service';
import { StationLocation } from '../models/location.model';

function addSeconds(iso: string, seconds: number): string {
  return new Date(new Date(iso).getTime() + seconds * 1000).toISOString();
}

function buildSegmentGeometry(
  points: [number, number][],
  curveOffsetFactor = 0.035,
): [number, number][] {
  if (points.length < 2) return points;
  const out: [number, number][] = [];
  for (let seg = 0; seg < points.length - 1; seg++) {
    const [lat1, lon1] = points[seg];
    const [lat2, lon2] = points[seg + 1];
    const dLat = lat2 - lat1;
    const dLon = lon2 - lon1;
    const steps = 12;
    const sign = seg % 2 === 0 ? 1 : -1;
    const midLat = (lat1 + lat2) / 2 - dLon * curveOffsetFactor * sign;
    const midLon = (lon1 + lon2) / 2 + dLat * curveOffsetFactor * sign;

    for (let s = 0; s < steps; s++) {
      const t = s / steps;
      const omt = 1 - t;
      const lat = omt * omt * lat1 + 2 * omt * t * midLat + t * t * lat2;
      const lon = omt * omt * lon1 + 2 * omt * t * midLon + t * t * lon2;
      out.push([lat, lon]);
    }
  }
  out.push(points[points.length - 1]);
  return out;
}

function makePlatform(seed: number, mode: LegMode): string | undefined {
  if (mode === 'walk' || mode === 'shared_bike') return undefined;
  if (mode === 'bus' || mode === 'tram') {
    const letters = ['A', 'B', 'C', 'D', 'E'];
    return `Bay ${letters[Math.abs(seed) % letters.length]}`;
  }
  return `Pl. ${(Math.abs(seed) % 16) + 1}`;
}

@Injectable({ providedIn: 'root' })
export class RoutingService {
  private readonly http = inject(HttpClient);
  private readonly locationIndex = inject(LocationIndexService);

  readonly apiEndpoint = '/api/v1/routes';
  readonly useMockBackend = false;

  queryRoutes(request: RouteQueryRequest): Observable<RouteQueryResponse> {
    if (!this.useMockBackend) {
      return this.http.post<RouteQueryResponse>(this.apiEndpoint, request).pipe(
        catchError(() =>
          of({
            queryId: `mock-${Date.now()}`,
            source: 'mock' as const,
            computedAtIso: new Date().toISOString(),
            itineraries: this.buildMockItineraries(request),
          }),
        ),
      );
    }

    const itineraries = this.buildMockItineraries(request);
    const response: RouteQueryResponse = {
      queryId: `mock-${Date.now()}`,
      source: 'mock',
      computedAtIso: new Date().toISOString(),
      itineraries,
    };

    return of(response).pipe(delay(220));
  }

  private buildMockItineraries(request: RouteQueryRequest): Itinerary[] {
    const { origin, destination, departureTimeIso } = request;
    const directDistM = Math.max(
      250,
      Math.round(
        haversineMeters(origin.lat, origin.lon, destination.lat, destination.lon),
      ),
    );

    const nearestOriginStation =
      origin.stationId !== undefined
        ? null
        : this.locationIndex.findNearestStation(origin.lat, origin.lon, 8000);
    const nearestDestStation =
      destination.stationId !== undefined
        ? null
        : this.locationIndex.findNearestStation(
            destination.lat,
            destination.lon,
            8000,
          );

    const startNode = nearestOriginStation
      ? {
          name: nearestOriginStation.station.name,
          lat: nearestOriginStation.station.lat,
          lon: nearestOriginStation.station.lon,
          stationId: nearestOriginStation.station.id,
          walkM: Math.max(120, Math.min(950, nearestOriginStation.distanceM ?? 240)),
        }
      : {
          name: origin.label,
          lat: origin.lat,
          lon: origin.lon,
          stationId: origin.stationId,
          walkM: 160,
        };

    const endNode = nearestDestStation
      ? {
          name: nearestDestStation.station.name,
          lat: nearestDestStation.station.lat,
          lon: nearestDestStation.station.lon,
          stationId: nearestDestStation.station.id,
          walkM: Math.max(120, Math.min(950, nearestDestStation.distanceM ?? 260)),
        }
      : {
          name: destination.label,
          lat: destination.lat,
          lon: destination.lon,
          stationId: destination.stationId,
          walkM: 180,
        };

    const corridorHubs = this.locationIndex.findCorridorHubs(
      startNode.lat,
      startNode.lon,
      endNode.lat,
      endNode.lon,
      6,
    );

    const hashSeed = Math.round(
      Math.abs(origin.lat * 1000 + destination.lon * 1000),
    );

    if (directDistM < 8500) {
      return this.buildUrbanItineraries(
        origin,
        destination,
        startNode,
        endNode,
        corridorHubs,
        departureTimeIso,
        directDistM,
        hashSeed,
      );
    }

    return this.buildIntercityItineraries(
      origin,
      destination,
      startNode,
      endNode,
      corridorHubs,
      departureTimeIso,
      directDistM,
      hashSeed,
    );
  }

  private buildIntercityItineraries(
    origin: RouteQueryRequest['origin'],
    destination: RouteQueryRequest['destination'],
    startNode: {
      name: string;
      lat: number;
      lon: number;
      stationId?: number;
      walkM: number;
    },
    endNode: {
      name: string;
      lat: number;
      lon: number;
      stationId?: number;
      walkM: number;
    },
    hubs: StationLocation[],
    depIso: string,
    directDistM: number,
    seed: number,
  ): Itinerary[] {
    const primaryHub = hubs[Math.floor(hubs.length / 2)] ?? null;
    const altHub1 = hubs[0] ?? null;
    const altHub2 = hubs.length >= 2 ? hubs[hubs.length - 1] : null;
    const isLongHaul = directDistM > 38000;

    const opt1 = this.assembleItinerary({
      id: 'itinerary-fastest',
      tag: 'Fastest',
      summaryTitle: primaryHub
        ? `Fastest via ${primaryHub.name}`
        : 'Direct InterCity Rail',
      depIso: addSeconds(depIso, 180),
      origin,
      destination,
      accessLeg: {
        mode: 'walk',
        to: startNode,
        distM: startNode.walkM,
      },
      transitSpecs: primaryHub
        ? [
            {
              mode: isLongHaul ? 'intercity_rail' : 'regional_rail',
              lineShortName: isLongHaul
                ? `IC ${(seed % 8) + 1}`
                : `RE ${(seed % 12) + 4}`,
              operator: 'SBB CFF FFS',
              from: startNode,
              to: {
                name: primaryHub.name,
                lat: primaryHub.lat,
                lon: primaryHub.lon,
                stationId: primaryHub.id,
              },
              intermStations: hubs.slice(0, Math.floor(hubs.length / 2)).slice(0, 2),
              speedKmh: isLongHaul ? 112 : 76,
              platformSeed: seed + 1,
            },
            {
              mode: isLongHaul ? 'intercity_rail' : 'suburban_rail',
              lineShortName: isLongHaul
                ? `IR ${(seed % 25) + 15}`
                : `S ${(seed % 18) + 2}`,
              operator: 'SBB CFF FFS',
              from: {
                name: primaryHub.name,
                lat: primaryHub.lat,
                lon: primaryHub.lon,
                stationId: primaryHub.id,
              },
              to: endNode,
              intermStations: hubs
                .slice(Math.floor(hubs.length / 2) + 1)
                .slice(0, 2),
              speedKmh: isLongHaul ? 104 : 68,
              platformSeed: seed + 7,
              transferSec: 420,
              transferWalkM: 140,
            },
          ]
        : [
            {
              mode: isLongHaul ? 'intercity_rail' : 'suburban_rail',
              lineShortName: isLongHaul
                ? `IC ${(seed % 8) + 1}`
                : `S ${(seed % 15) + 3}`,
              operator: 'SBB CFF FFS',
              from: startNode,
              to: endNode,
              intermStations: hubs.slice(0, 3),
              speedKmh: isLongHaul ? 108 : 66,
              platformSeed: seed + 3,
            },
          ],
      egressLeg: {
        mode: 'walk',
        from: endNode,
        distM: endNode.walkM,
      },
      fareChf: Math.max(4.6, Math.round((directDistM / 1000) * 0.34 * 5) / 5),
    });

    const opt2Specs =
      altHub1 && altHub2 && altHub1.id !== altHub2.id
        ? [
            {
              mode: 'suburban_rail' as LegMode,
              lineShortName: `S ${(seed % 19) + 5}`,
              operator: 'SBB / ZVV',
              from: startNode,
              to: {
                name: altHub1.name,
                lat: altHub1.lat,
                lon: altHub1.lon,
                stationId: altHub1.id,
              },
              intermStations: [],
              speedKmh: 62,
              platformSeed: seed + 2,
            },
            {
              mode: 'regional_rail' as LegMode,
              lineShortName: `IR ${(seed % 30) + 35}`,
              operator: 'SOB / BLS',
              from: {
                name: altHub1.name,
                lat: altHub1.lat,
                lon: altHub1.lon,
                stationId: altHub1.id,
              },
              to: {
                name: altHub2.name,
                lat: altHub2.lat,
                lon: altHub2.lon,
                stationId: altHub2.id,
              },
              intermStations: primaryHub && primaryHub.id !== altHub1.id && primaryHub.id !== altHub2.id ? [primaryHub] : [],
              speedKmh: 92,
              platformSeed: seed + 9,
              transferSec: 360,
              transferWalkM: 115,
            },
            {
              mode: 'bus' as LegMode,
              lineShortName: `Bus ${(seed % 70) + 12}`,
              operator: 'PostAuto',
              from: {
                name: altHub2.name,
                lat: altHub2.lat,
                lon: altHub2.lon,
                stationId: altHub2.id,
              },
              to: endNode,
              intermStations: [],
              speedKmh: 44,
              platformSeed: seed + 14,
              transferSec: 300,
              transferWalkM: 95,
            },
          ]
        : [
            {
              mode: 'regional_rail' as LegMode,
              lineShortName: `RE ${(seed % 14) + 2}`,
              operator: 'BLS / SBB',
              from: startNode,
              to: endNode,
              intermStations: hubs.slice(0, 2),
              speedKmh: 78,
              platformSeed: seed + 5,
            },
          ];

    const opt2 = this.assembleItinerary({
      id: 'itinerary-regional',
      tag: 'Regional',
      summaryTitle:
        altHub1 && altHub2 && altHub1.id !== altHub2.id
          ? `Rail + Bus via ${altHub1.name}`
          : 'Regional Rail Connection',
      depIso: addSeconds(depIso, 780),
      origin,
      destination,
      accessLeg: {
        mode: 'walk',
        to: startNode,
        distM: startNode.walkM,
      },
      transitSpecs: opt2Specs,
      egressLeg: {
        mode: 'walk',
        from: endNode,
        distM: Math.max(90, Math.round(endNode.walkM * 0.7)),
      },
      fareChf: Math.max(4.4, Math.round((directDistM / 1000) * 0.29 * 5) / 5),
    });

    const bikeHub = altHub1 && haversineMeters(origin.lat, origin.lon, altHub1.lat, altHub1.lon) < 6000
      ? {
          name: altHub1.name,
          lat: altHub1.lat,
          lon: altHub1.lon,
          stationId: altHub1.id,
        }
      : startNode;

    const bikeDist = Math.max(
      650,
      Math.round(haversineMeters(origin.lat, origin.lon, bikeHub.lat, bikeHub.lon)),
    );

    const opt3 = this.assembleItinerary({
      id: 'itinerary-bike-rail',
      tag: 'Bike + Rail',
      summaryTitle: `PubliBike + Express Rail`,
      depIso: addSeconds(depIso, 420),
      origin,
      destination,
      accessLeg: {
        mode: 'shared_bike',
        to: bikeHub,
        distM: Math.min(4200, bikeDist),
      },
      transitSpecs: [
        {
          mode: isLongHaul ? 'high_speed_rail' : 'intercity_rail',
          lineShortName: isLongHaul ? `EC ${(seed % 50) + 52}` : `IC ${(seed % 6) + 2}`,
          operator: 'SBB CFF FFS',
          from: bikeHub,
          to: endNode,
          intermStations: primaryHub ? [primaryHub] : [],
          speedKmh: isLongHaul ? 118 : 96,
          platformSeed: seed + 11,
          transferSec: 240,
          transferWalkM: 85,
        },
      ],
      egressLeg: {
        mode: 'walk',
        from: endNode,
        distM: endNode.walkM,
      },
      fareChf: Math.max(5.5, Math.round(((directDistM / 1000) * 0.34 + 3.0) * 5) / 5),
    });

    const sorted = [opt1, opt3, opt2].sort(
      (a, b) => a.totalDurationSec - b.totalDurationSec,
    );
    if (sorted[0].id !== 'itinerary-fastest') {
      sorted[0].tag = 'Fastest · ' + sorted[0].tag;
      opt1.tag = 'Rail Standard';
      if (opt1.summaryTitle.startsWith('Fastest ')) {
        opt1.summaryTitle = opt1.summaryTitle.replace('Fastest ', 'Rail ');
      }
    }
    return sorted;
  }

  private buildUrbanItineraries(
    origin: RouteQueryRequest['origin'],
    destination: RouteQueryRequest['destination'],
    startNode: {
      name: string;
      lat: number;
      lon: number;
      stationId?: number;
      walkM: number;
    },
    endNode: {
      name: string;
      lat: number;
      lon: number;
      stationId?: number;
      walkM: number;
    },
    hubs: StationLocation[],
    depIso: string,
    directDistM: number,
    seed: number,
  ): Itinerary[] {
    const midHub = hubs[0] ?? null;

    const opt1 = this.assembleItinerary({
      id: 'itinerary-urban-tram',
      tag: 'Fastest',
      summaryTitle: 'Direct Tram Connection',
      depIso: addSeconds(depIso, 120),
      origin,
      destination,
      accessLeg: { mode: 'walk', to: startNode, distM: startNode.walkM },
      transitSpecs: [
        {
          mode: 'tram',
          lineShortName: `Tram ${(seed % 14) + 2}`,
          operator: 'Local Transit',
          from: startNode,
          to: endNode,
          intermStations: hubs.slice(0, 2),
          speedKmh: 21,
          platformSeed: seed + 1,
        },
      ],
      egressLeg: { mode: 'walk', from: endNode, distM: endNode.walkM },
      fareChf: 4.4,
    });

    const transferPoint = midHub
      ? { name: midHub.name, lat: midHub.lat, lon: midHub.lon, stationId: midHub.id }
      : {
          name: 'Central Transfer Point',
          lat: (startNode.lat + endNode.lat) / 2 + 0.002,
          lon: (startNode.lon + endNode.lon) / 2 - 0.002,
        };

    const opt2 = this.assembleItinerary({
      id: 'itinerary-urban-transfer',
      tag: 'Frequent',
      summaryTitle: `Bus + S-Bahn via ${transferPoint.name}`,
      depIso: addSeconds(depIso, 300),
      origin,
      destination,
      accessLeg: {
        mode: 'walk',
        to: startNode,
        distM: Math.max(100, Math.round(startNode.walkM * 0.85)),
      },
      transitSpecs: [
        {
          mode: 'bus',
          lineShortName: `Bus ${(seed % 50) + 31}`,
          operator: 'City Bus',
          from: startNode,
          to: transferPoint,
          intermStations: [],
          speedKmh: 24,
          platformSeed: seed + 2,
        },
        {
          mode: 'suburban_rail',
          lineShortName: `S ${(seed % 12) + 3}`,
          operator: 'SBB CFF FFS',
          from: transferPoint,
          to: endNode,
          intermStations: [],
          speedKmh: 48,
          platformSeed: seed + 6,
          transferSec: 240,
          transferWalkM: 90,
        },
      ],
      egressLeg: { mode: 'walk', from: endNode, distM: endNode.walkM },
      fareChf: 4.4,
    });

    const bikeLegDist = Math.round(directDistM * 1.18);
    const bikeDur = Math.max(240, Math.round(bikeLegDist / 4.4));
    const dep3 = addSeconds(depIso, 60);
    const arr3 = addSeconds(dep3, bikeDur);
    const opt3: Itinerary = {
      id: 'itinerary-urban-bike',
      tag: 'Micromobility',
      summaryTitle: 'PubliBike E-Bike Direct',
      departureTimeIso: dep3,
      arrivalTimeIso: arr3,
      totalDurationSec: bikeDur,
      totalWalkSec: 120,
      totalWalkM: 150,
      transfersCount: 0,
      fareEstimateChf: 3.5,
      legs: [
        {
          id: 'itinerary-urban-bike-leg-0',
          mode: 'shared_bike',
          modeLabel: LEG_MODE_STYLE.shared_bike.label,
          lineShortName: 'PubliBike',
          headsign: destination.label,
          operator: 'sharedmobility.ch',
          from: { name: origin.label, lat: origin.lat, lon: origin.lon, timeIso: dep3 },
          to: { name: destination.label, lat: destination.lat, lon: destination.lon, timeIso: arr3 },
          intermediateStops: [],
          durationSec: bikeDur,
          distanceM: bikeLegDist,
          geometry: buildSegmentGeometry(
            [
              [origin.lat, origin.lon],
              [destination.lat, destination.lon],
            ],
            0.06,
          ),
          color: LEG_MODE_STYLE.shared_bike.color,
          notes: 'Dock-to-dock e-bike (GBFS availability verified)',
        },
      ],
      transfers: [],
    };

    return [opt1, opt2, opt3].sort(
      (a, b) => a.totalDurationSec - b.totalDurationSec,
    );
  }

  private assembleItinerary(cfg: {
    id: string;
    tag: string;
    summaryTitle: string;
    depIso: string;
    origin: RouteQueryRequest['origin'];
    destination: RouteQueryRequest['destination'];
    accessLeg: {
      mode: 'walk' | 'shared_bike';
      to: { name: string; lat: number; lon: number; stationId?: number };
      distM: number;
    };
    transitSpecs: {
      mode: LegMode;
      lineShortName: string;
      operator: string;
      from: { name: string; lat: number; lon: number; stationId?: number };
      to: { name: string; lat: number; lon: number; stationId?: number };
      intermStations: StationLocation[];
      speedKmh: number;
      platformSeed: number;
      transferSec?: number;
      transferWalkM?: number;
    }[];
    egressLeg: {
      mode: 'walk';
      from: { name: string; lat: number; lon: number; stationId?: number };
      distM: number;
    };
    fareChf: number;
  }): Itinerary {
    const legs: TripLeg[] = [];
    const transfers: TransferSegment[] = [];
    let cursor = cfg.depIso;
    let totalWalkSec = 0;
    let totalWalkM = 0;

    const accessSpeedMs = cfg.accessLeg.mode === 'shared_bike' ? 4.3 : 1.25;
    const accessDur = Math.max(90, Math.round(cfg.accessLeg.distM / accessSpeedMs));
    const accessEnd = addSeconds(cursor, accessDur);
    if (cfg.accessLeg.mode === 'walk') {
      totalWalkSec += accessDur;
      totalWalkM += cfg.accessLeg.distM;
    }

    const accessStyle = LEG_MODE_STYLE[cfg.accessLeg.mode];
    const accessStartLat = cfg.origin.lat;
    const accessStartLon = cfg.origin.lon;

    const sameAccessPt =
      haversineMeters(
        accessStartLat,
        accessStartLon,
        cfg.accessLeg.to.lat,
        cfg.accessLeg.to.lon,
      ) < 25;
    const accessGeom: [number, number][] = sameAccessPt
      ? [
          [accessStartLat - 0.0008, accessStartLon - 0.0008],
          [cfg.accessLeg.to.lat, cfg.accessLeg.to.lon],
        ]
      : buildSegmentGeometry(
          [
            [accessStartLat, accessStartLon],
            [cfg.accessLeg.to.lat, cfg.accessLeg.to.lon],
          ],
          0.02,
        );

    legs.push({
      id: `${cfg.id}-access`,
      mode: cfg.accessLeg.mode,
      modeLabel: accessStyle.label,
      lineShortName: cfg.accessLeg.mode === 'shared_bike' ? 'PubliBike' : undefined,
      operator: cfg.accessLeg.mode === 'shared_bike' ? 'sharedmobility.ch' : undefined,
      from: {
        name: cfg.origin.label,
        lat: cfg.origin.lat,
        lon: cfg.origin.lon,
        timeIso: cursor,
      },
      to: {
        name: cfg.accessLeg.to.name,
        lat: cfg.accessLeg.to.lat,
        lon: cfg.accessLeg.to.lon,
        stationId: cfg.accessLeg.to.stationId,
        timeIso: accessEnd,
      },
      intermediateStops: [],
      durationSec: accessDur,
      distanceM: cfg.accessLeg.distM,
      geometry: accessGeom,
      color: accessStyle.color,
      isDashed: accessStyle.dashed,
      notes:
        cfg.accessLeg.mode === 'shared_bike'
          ? 'Bike dock adjacent to station entrance'
          : 'Pedestrian access to departure platform',
    });

    cursor = addSeconds(accessEnd, 60);

    for (let i = 0; i < cfg.transitSpecs.length; i++) {
      const spec = cfg.transitSpecs[i];
      if (i > 0) {
        const xferSec = spec.transferSec ?? 360;
        const xferWalkM = spec.transferWalkM ?? 120;
        const prevLeg = legs[legs.length - 1];
        transfers.push({
          afterLegId: prevLeg.id,
          stationName: spec.from.name,
          lat: spec.from.lat,
          lon: spec.from.lon,
          durationSec: xferSec,
          walkDistanceM: xferWalkM,
          fromPlatform: prevLeg.to.platform,
          toPlatform: makePlatform(spec.platformSeed, spec.mode),
        });
        totalWalkM += xferWalkM;
        totalWalkSec += Math.round(xferWalkM / 1.2);
        cursor = addSeconds(cursor, xferSec);
      }

      const rawDist = Math.max(
        900,
        Math.round(
          haversineMeters(spec.from.lat, spec.from.lon, spec.to.lat, spec.to.lon) *
            1.14,
        ),
      );
      const durSec = Math.max(
        240,
        Math.round((rawDist / 1000 / spec.speedKmh) * 3600),
      );
      const legEnd = addSeconds(cursor, durSec);
      const style = LEG_MODE_STYLE[spec.mode];

      const intermStops: RouteStopPoint[] = spec.intermStations.map((st, idx) => {
        const frac = (idx + 1) / (spec.intermStations.length + 1);
        return {
          name: st.name,
          lat: st.lat,
          lon: st.lon,
          stationId: st.id,
          timeIso: addSeconds(cursor, Math.round(durSec * frac)),
          platform: makePlatform(spec.platformSeed + idx + 2, spec.mode),
        };
      });

      const waypoints: [number, number][] = [
        [spec.from.lat, spec.from.lon],
        ...intermStops.map((s) => [s.lat, s.lon] as [number, number]),
        [spec.to.lat, spec.to.lon],
      ];

      legs.push({
        id: `${cfg.id}-transit-${i}`,
        mode: spec.mode,
        modeLabel: style.label,
        lineShortName: spec.lineShortName,
        headsign: spec.to.name,
        operator: spec.operator,
        from: {
          name: spec.from.name,
          lat: spec.from.lat,
          lon: spec.from.lon,
          stationId: spec.from.stationId,
          timeIso: cursor,
          platform: makePlatform(spec.platformSeed, spec.mode),
          isTransfer: i > 0,
        },
        to: {
          name: spec.to.name,
          lat: spec.to.lat,
          lon: spec.to.lon,
          stationId: spec.to.stationId,
          timeIso: legEnd,
          platform: makePlatform(spec.platformSeed + 4, spec.mode),
          isTransfer: i < cfg.transitSpecs.length - 1,
        },
        intermediateStops: intermStops,
        durationSec: durSec,
        distanceM: rawDist,
        geometry: buildSegmentGeometry(waypoints, 0.03),
        color: style.color,
      });

      cursor = legEnd;
    }

    const egressDur = Math.max(90, Math.round(cfg.egressLeg.distM / 1.25));
    const egressEnd = addSeconds(cursor, egressDur);
    totalWalkSec += egressDur;
    totalWalkM += cfg.egressLeg.distM;

    const sameEgressPt =
      haversineMeters(
        cfg.egressLeg.from.lat,
        cfg.egressLeg.from.lon,
        cfg.destination.lat,
        cfg.destination.lon,
      ) < 25;
    const egressGeom: [number, number][] = sameEgressPt
      ? [
          [cfg.egressLeg.from.lat, cfg.egressLeg.from.lon],
          [cfg.destination.lat + 0.0008, cfg.destination.lon + 0.0008],
        ]
      : buildSegmentGeometry(
          [
            [cfg.egressLeg.from.lat, cfg.egressLeg.from.lon],
            [cfg.destination.lat, cfg.destination.lon],
          ],
          0.02,
        );

    legs.push({
      id: `${cfg.id}-egress`,
      mode: 'walk',
      modeLabel: LEG_MODE_STYLE.walk.label,
      from: {
        name: cfg.egressLeg.from.name,
        lat: cfg.egressLeg.from.lat,
        lon: cfg.egressLeg.from.lon,
        stationId: cfg.egressLeg.from.stationId,
        timeIso: cursor,
      },
      to: {
        name: cfg.destination.label,
        lat: cfg.destination.lat,
        lon: cfg.destination.lon,
        timeIso: egressEnd,
      },
      intermediateStops: [],
      durationSec: egressDur,
      distanceM: cfg.egressLeg.distM,
      geometry: egressGeom,
      color: LEG_MODE_STYLE.walk.color,
      isDashed: true,
      notes: 'Pedestrian walk to final destination',
    });

    const totalDurationSec = Math.round(
      (new Date(egressEnd).getTime() - new Date(cfg.depIso).getTime()) / 1000,
    );

    return {
      id: cfg.id,
      tag: cfg.tag,
      summaryTitle: cfg.summaryTitle,
      departureTimeIso: cfg.depIso,
      arrivalTimeIso: egressEnd,
      totalDurationSec,
      totalWalkSec,
      totalWalkM,
      transfersCount: Math.max(0, cfg.transitSpecs.length - 1),
      legs,
      transfers,
      fareEstimateChf: cfg.fareChf,
    };
  }
}
