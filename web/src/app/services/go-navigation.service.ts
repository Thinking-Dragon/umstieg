import { Injectable, OnDestroy, computed, effect, inject, signal } from '@angular/core';
import {
  GoNextPreview,
  GoPhase,
  GoPosition,
  GoSnapshot,
  GoStopStatus,
  GoUrgency,
  TurnDirection,
} from '../models/go-navigation.model';
import { Itinerary, RouteStopPoint, TransferSegment, TripLeg } from '../models/routing.model';
import { GeolocationService } from './geolocation.service';

interface PreparedLeg {
  leg: TripLeg;
  points: [number, number][];
  cumDistM: number[];
  totalM: number;
  stops: RouteStopPoint[];
  stopAlongM: number[];
  isActiveTransport: boolean;
}

interface ProjectionResult {
  crossTrackM: number;
  alongM: number;
  point: [number, number];
  tangentDeg: number;
}

interface TurnHint {
  direction: TurnDirection;
  distanceM: number;
  label: string;
}

interface SimSegment {
  legIndex: number;
  startRatio: number;
  endRatio: number;
}

interface WakeLockSentinelLike {
  release(): Promise<void>;
}

const EARTH_RADIUS_M = 6_371_000;
const WALK_SPEED_MPS = 1.35;
const BIKE_SPEED_MPS = 4.2;
const SIM_TOTAL_SECONDS = 48;

function toRad(deg: number): number {
  return (deg * Math.PI) / 180;
}

function toDeg(rad: number): number {
  return (rad * 180) / Math.PI;
}

function haversineM(lat1: number, lon1: number, lat2: number, lon2: number): number {
  const dLat = toRad(lat2 - lat1);
  const dLon = toRad(lon2 - lon1);
  const a =
    Math.sin(dLat / 2) * Math.sin(dLat / 2) +
    Math.cos(toRad(lat1)) *
      Math.cos(toRad(lat2)) *
      Math.sin(dLon / 2) *
      Math.sin(dLon / 2);
  return 2 * EARTH_RADIUS_M * Math.atan2(Math.sqrt(a), Math.sqrt(1 - a));
}

function bearingDeg(lat1: number, lon1: number, lat2: number, lon2: number): number {
  const phi1 = toRad(lat1);
  const phi2 = toRad(lat2);
  const dLon = toRad(lon2 - lon1);
  const y = Math.sin(dLon) * Math.cos(phi2);
  const x =
    Math.cos(phi1) * Math.sin(phi2) -
    Math.sin(phi1) * Math.cos(phi2) * Math.cos(dLon);
  return (toDeg(Math.atan2(y, x)) + 360) % 360;
}

function compassCardinal(deg: number): string {
  const dirs = ['N', 'NE', 'E', 'SE', 'S', 'SW', 'W', 'NW'];
  return dirs[Math.round(((deg % 360) + 360) % 360 / 45) % 8];
}

function formatDistanceShort(meters: number): string {
  const m = Math.max(0, Math.round(meters));
  if (m < 50) return `${Math.max(5, Math.round(m / 5) * 5)} m`;
  if (m < 1000) return `${Math.round(m / 10) * 10} m`;
  return `${(m / 1000).toFixed(1)} km`;
}

function formatClock(iso: string): string {
  const match = /^\d{4}-\d{2}-\d{2}T(\d{2}:\d{2}):\d{2}[+-]\d{2}:\d{2}$/.exec(iso);
  if (match) return match[1];
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '--:--';
  return d.toLocaleTimeString(undefined, {
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  });
}

function projectPointOnPolyline(
  lat: number,
  lon: number,
  pts: [number, number][],
  cumDistM: number[],
): ProjectionResult {
  if (pts.length === 0) {
    return { crossTrackM: 0, alongM: 0, point: [lat, lon], tangentDeg: 0 };
  }
  if (pts.length === 1) {
    return {
      crossTrackM: haversineM(lat, lon, pts[0][0], pts[0][1]),
      alongM: 0,
      point: pts[0],
      tangentDeg: bearingDeg(lat, lon, pts[0][0], pts[0][1]),
    };
  }

  const cosLat = Math.max(0.05, Math.cos(toRad(lat)));
  const mPerDegLat = 111_320;
  const mPerDegLon = 111_320 * cosLat;

  let bestDistSq = Number.POSITIVE_INFINITY;
  let bestPoint: [number, number] = pts[0];
  let bestAlongM = 0;
  let bestTangent = 0;

  for (let i = 0; i < pts.length - 1; i++) {
    const a = pts[i];
    const b = pts[i + 1];
    const ax = (a[1] - lon) * mPerDegLon;
    const ay = (a[0] - lat) * mPerDegLat;
    const bx = (b[1] - lon) * mPerDegLon;
    const by = (b[0] - lat) * mPerDegLat;
    const dx = bx - ax;
    const dy = by - ay;
    const segLenSq = dx * dx + dy * dy;
    let t = 0;
    if (segLenSq > 1e-6) {
      t = Math.max(0, Math.min(1, -(ax * dx + ay * dy) / segLenSq));
    }
    const px = ax + t * dx;
    const py = ay + t * dy;
    const dSq = px * px + py * py;
    if (dSq < bestDistSq) {
      bestDistSq = dSq;
      const pLat = a[0] + t * (b[0] - a[0]);
      const pLon = a[1] + t * (b[1] - a[1]);
      bestPoint = [pLat, pLon];
      const segDist = cumDistM[i + 1] - cumDistM[i];
      bestAlongM = cumDistM[i] + t * segDist;
      bestTangent = bearingDeg(a[0], a[1], b[0], b[1]);
    }
  }

  return {
    crossTrackM: Math.sqrt(bestDistSq),
    alongM: bestAlongM,
    point: bestPoint,
    tangentDeg: bestTangent,
  };
}

function interpolateOnPolyline(
  pts: [number, number][],
  cumDistM: number[],
  targetAlongM: number,
): { point: [number, number]; headingDeg: number } {
  if (pts.length === 0) {
    return { point: [0, 0], headingDeg: 0 };
  }
  if (pts.length === 1 || targetAlongM <= 0) {
    const h = pts.length > 1 ? bearingDeg(pts[0][0], pts[0][1], pts[1][0], pts[1][1]) : 0;
    return { point: pts[0], headingDeg: h };
  }
  const total = cumDistM[cumDistM.length - 1];
  if (targetAlongM >= total) {
    const n = pts.length;
    const h = bearingDeg(pts[n - 2][0], pts[n - 2][1], pts[n - 1][0], pts[n - 1][1]);
    return { point: pts[n - 1], headingDeg: h };
  }
  for (let i = 0; i < cumDistM.length - 1; i++) {
    const d0 = cumDistM[i];
    const d1 = cumDistM[i + 1];
    if (targetAlongM >= d0 && targetAlongM <= d1) {
      const span = Math.max(1e-6, d1 - d0);
      const t = (targetAlongM - d0) / span;
      const a = pts[i];
      const b = pts[i + 1];
      return {
        point: [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])],
        headingDeg: bearingDeg(a[0], a[1], b[0], b[1]),
      };
    }
  }
  const last = pts[pts.length - 1];
  return { point: last, headingDeg: 0 };
}

function detectNextTurn(prep: PreparedLeg, alongM: number): TurnHint | null {
  const { points, cumDistM, totalM } = prep;
  if (points.length < 3 || totalM < 35) return null;

  const minLookAhead = alongM + 14;
  const maxLookAhead = Math.min(totalM - 12, alongM + 320);
  if (minLookAhead >= maxLookAhead) return null;

  for (let i = 1; i < points.length - 1; i++) {
    const d = cumDistM[i];
    if (d < minLookAhead) continue;
    if (d > maxLookAhead) break;

    const prevSample = interpolateOnPolyline(points, cumDistM, Math.max(0, d - 16)).point;
    const nextSample = interpolateOnPolyline(points, cumDistM, Math.min(totalM, d + 18)).point;
    const cur = points[i];

    if (
      haversineM(prevSample[0], prevSample[1], cur[0], cur[1]) < 4 ||
      haversineM(cur[0], cur[1], nextSample[0], nextSample[1]) < 4
    ) {
      continue;
    }

    const inBear = bearingDeg(prevSample[0], prevSample[1], cur[0], cur[1]);
    const outBear = bearingDeg(cur[0], cur[1], nextSample[0], nextSample[1]);
    const delta = ((outBear - inBear + 540) % 360) - 180;
    const absDelta = Math.abs(delta);
    if (absDelta < 32) continue;

    let direction: TurnDirection;
    let label: string;
    if (delta <= -135) {
      direction = 'sharp_left';
      label = 'Sharp left';
    } else if (delta <= -45) {
      direction = 'left';
      label = 'Turn left';
    } else if (delta < 0) {
      direction = 'slight_left';
      label = 'Bear left';
    } else if (delta >= 135) {
      direction = 'sharp_right';
      label = 'Sharp right';
    } else if (delta >= 45) {
      direction = 'right';
      label = 'Turn right';
    } else {
      direction = 'slight_right';
      label = 'Bear right';
    }

    return {
      direction,
      distanceM: Math.max(5, d - alongM),
      label,
    };
  }

  return null;
}

function prepareLegs(itinerary: Itinerary): PreparedLeg[] {
  return itinerary.legs.map((leg) => {
    const stops: RouteStopPoint[] = [leg.from, ...leg.intermediateStops, leg.to];
    const rawPts: [number, number][] =
      leg.geometry && leg.geometry.length >= 2
        ? leg.geometry
        : stops.map((s) => [s.lat, s.lon] as [number, number]);

    const points: [number, number][] = [];
    for (const p of rawPts) {
      if (
        points.length === 0 ||
        haversineM(points[points.length - 1][0], points[points.length - 1][1], p[0], p[1]) > 0.5
      ) {
        points.push(p);
      }
    }
    if (points.length === 1) {
      points.push([leg.to.lat, leg.to.lon]);
    }

    const cumDistM: number[] = [0];
    for (let i = 1; i < points.length; i++) {
      cumDistM.push(
        cumDistM[i - 1] +
          haversineM(points[i - 1][0], points[i - 1][1], points[i][0], points[i][1]),
      );
    }
    const totalM = cumDistM[cumDistM.length - 1];

    const stopAlongM: number[] = [];
    let floorAlong = 0;
    for (let i = 0; i < stops.length; i++) {
      if (i === 0) {
        stopAlongM.push(0);
      } else if (i === stops.length - 1) {
        stopAlongM.push(totalM);
      } else {
        const proj = projectPointOnPolyline(stops[i].lat, stops[i].lon, points, cumDistM);
        const clamped = Math.max(floorAlong, Math.min(totalM, proj.alongM));
        stopAlongM.push(clamped);
        floorAlong = clamped;
      }
    }

    return {
      leg,
      points,
      cumDistM,
      totalM,
      stops,
      stopAlongM,
      isActiveTransport: leg.mode === 'walk' || leg.mode === 'shared_bike',
    };
  });
}

function buildSimSegments(preps: PreparedLeg[]): SimSegment[] {
  if (preps.length === 0) return [];
  const weights = preps.map((p) => {
    const base = p.isActiveTransport ? 0.9 : Math.max(1.2, Math.min(3.5, p.stops.length * 0.45));
    return Math.max(0.6, base);
  });
  const totalW = weights.reduce((a, b) => a + b, 0);
  const segs: SimSegment[] = [];
  let acc = 0;
  for (let i = 0; i < preps.length; i++) {
    const startRatio = acc / totalW;
    acc += weights[i];
    const endRatio = i === preps.length - 1 ? 1 : acc / totalW;
    segs.push({ legIndex: i, startRatio, endRatio });
  }
  return segs;
}

function findTransferAfter(
  itinerary: Itinerary,
  legId: string,
): TransferSegment | null {
  return itinerary.transfers.find((t) => t.afterLegId === legId) ?? null;
}

function buildNextPreview(
  itinerary: Itinerary,
  activeLegIdx: number,
): GoNextPreview | null {
  const nextLeg = itinerary.legs[activeLegIdx + 1];
  if (!nextLeg) return null;
  const curLeg = itinerary.legs[activeLegIdx];
  const xfer = curLeg ? findTransferAfter(itinerary, curLeg.id) : null;

  if (nextLeg.mode === 'walk' || nextLeg.mode === 'shared_bike') {
    const afterWalk = itinerary.legs[activeLegIdx + 2];
    const action = nextLeg.mode === 'shared_bike' ? 'Cycle' : 'Walk';
    const mins = Math.max(1, Math.round(nextLeg.durationSec / 60));
    if (afterWalk) {
      const nextLine = afterWalk.lineShortName || afterWalk.modeLabel;
      return {
        title: `${action} ${mins} min to ${nextLeg.to.name}`,
        subtitle: `Then ${nextLine}${afterWalk.from.platform ? ' · ' + afterWalk.from.platform : ''}`,
        mode: nextLeg.mode,
        color: nextLeg.color,
      };
    }
    return {
      title: `${action} ${mins} min to ${nextLeg.to.name}`,
      subtitle: formatDistanceShort(nextLeg.distanceM),
      mode: nextLeg.mode,
      color: nextLeg.color,
    };
  }

  const lineName = nextLeg.lineShortName || nextLeg.modeLabel;
  const parts: string[] = [];
  if (xfer) {
    parts.push(`Transfer ${Math.max(1, Math.round(xfer.durationSec / 60))} min`);
  }
  if (nextLeg.from.platform) {
    parts.push(nextLeg.from.platform);
  }
  parts.push(`Dep. ${formatClock(nextLeg.from.timeIso)}`);
  return {
    title: `Board ${lineName}${nextLeg.headsign ? ' towards ' + nextLeg.headsign : ''}`,
    subtitle: parts.join(' · '),
    mode: nextLeg.mode,
    lineShortName: nextLeg.lineShortName,
    color: nextLeg.color,
  };
}

@Injectable({ providedIn: 'root' })
export class GoNavigationService implements OnDestroy {
  private readonly geo = inject(GeolocationService);

  readonly activeItinerary = signal<Itinerary | null>(null);
  readonly isActive = computed(() => this.activeItinerary() !== null);
  readonly followUser = signal<boolean>(true);
  readonly audioEnabled = signal<boolean>(false);
  readonly simulated = signal<boolean>(false);
  readonly simPlaying = signal<boolean>(false);
  readonly simProgress = signal<number>(0);
  readonly nowMs = signal<number>(Date.now());

  private preparedLegs = signal<PreparedLeg[]>([]);
  private simSegments: SimSegment[] = [];
  private highWaterLegIndex = 0;
  private highWaterAlongM = 0;
  private lastAnnouncedKey = '';
  private clockTimer: ReturnType<typeof setInterval> | null = null;
  private simTimer: ReturnType<typeof setInterval> | null = null;
  private wakeLock: WakeLockSentinelLike | null = null;

  private readonly onVisibilityChange = (): void => {
    if (document.visibilityState === 'visible' && this.isActive()) {
      void this.acquireWakeLock();
    }
  };

  readonly activePosition = computed<GoPosition | null>(() => {
    if (!this.isActive()) return null;
    if (this.simulated()) {
      return this.computeSimulatedPosition(this.simProgress());
    }
    const g = this.geo.state();
    if (g.status === 'granted' && g.lat !== undefined && g.lon !== undefined) {
      return {
        lat: g.lat,
        lon: g.lon,
        accuracyM: g.accuracyM,
        headingDeg: g.headingDeg ?? null,
        speedMps: g.speedMps ?? null,
        simulated: false,
      };
    }
    return null;
  });

  readonly snapshot = computed<GoSnapshot | null>(() => {
    const itinerary = this.activeItinerary();
    if (!itinerary) return null;
    const preps = this.preparedLegs();
    const pos = this.activePosition();
    const now = this.nowMs();
    const isSim = this.simulated();
    const isPlaying = this.simPlaying();
    const simProg = this.simProgress();

    return this.evaluateSnapshot(itinerary, preps, pos, now, isSim, isPlaying, simProg);
  });

  constructor() {
    effect(() => {
      const snap = this.snapshot();
      if (!snap || !snap.active) return;
      if (snap.activeLegIndex > this.highWaterLegIndex) {
        this.highWaterLegIndex = snap.activeLegIndex;
        this.highWaterAlongM = 0;
      }
      if (
        snap.announcementKey &&
        snap.announcementKey !== this.lastAnnouncedKey &&
        snap.announcementText
      ) {
        this.lastAnnouncedKey = snap.announcementKey;
        this.triggerAlerts(snap.announcementText, snap.urgency);
      }
    });
  }

  ngOnDestroy(): void {
    this.stop();
  }

  start(itinerary: Itinerary): void {
    this.stopTimers();
    this.highWaterLegIndex = 0;
    this.highWaterAlongM = 0;
    this.lastAnnouncedKey = '';
    const preps = prepareLegs(itinerary);
    this.simSegments = buildSimSegments(preps);
    this.preparedLegs.set(preps);
    this.simulated.set(false);
    this.simPlaying.set(false);
    this.simProgress.set(0);
    this.followUser.set(true);
    this.nowMs.set(Date.now());
    this.activeItinerary.set(itinerary);

    this.geo.startWatching();
    this.clockTimer = setInterval(() => {
      this.nowMs.set(Date.now());
    }, 5000);

    if (typeof document !== 'undefined') {
      document.addEventListener('visibilitychange', this.onVisibilityChange);
    }
    void this.acquireWakeLock();
  }

  stop(): void {
    this.stopTimers();
    this.geo.stopWatching();
    this.activeItinerary.set(null);
    this.preparedLegs.set([]);
    this.simSegments = [];
    this.simulated.set(false);
    this.simPlaying.set(false);
    this.simProgress.set(0);
    this.highWaterLegIndex = 0;
    this.highWaterAlongM = 0;
    this.lastAnnouncedKey = '';

    if (typeof document !== 'undefined') {
      document.removeEventListener('visibilitychange', this.onVisibilityChange);
    }
    void this.releaseWakeLock();
    if (typeof window !== 'undefined' && 'speechSynthesis' in window) {
      window.speechSynthesis.cancel();
    }
  }

  toggleFollowUser(): void {
    this.followUser.update((v) => !v);
  }

  setFollowUser(follow: boolean): void {
    this.followUser.set(follow);
  }

  toggleAudio(): void {
    const next = !this.audioEnabled();
    this.audioEnabled.set(next);
    if (!next && typeof window !== 'undefined' && 'speechSynthesis' in window) {
      window.speechSynthesis.cancel();
    }
  }

  startSimulation(): void {
    if (!this.isActive()) return;
    this.highWaterLegIndex = 0;
    this.highWaterAlongM = 0;
    this.lastAnnouncedKey = '';
    this.simulated.set(true);
    if (this.simProgress() >= 0.995) {
      this.simProgress.set(0);
    }
    this.simPlaying.set(true);
    this.followUser.set(true);
    this.ensureSimTimer();
  }

  toggleSimPlay(): void {
    if (!this.simulated()) {
      this.startSimulation();
      return;
    }
    if (this.simPlaying()) {
      this.simPlaying.set(false);
      this.clearSimTimer();
    } else {
      if (this.simProgress() >= 0.995) {
        this.highWaterLegIndex = 0;
        this.highWaterAlongM = 0;
        this.simProgress.set(0);
      }
      this.simPlaying.set(true);
      this.ensureSimTimer();
    }
  }

  scrubSimulation(ratio: number): void {
    const clamped = Math.max(0, Math.min(1, ratio));
    this.highWaterLegIndex = 0;
    this.highWaterAlongM = 0;
    this.lastAnnouncedKey = '';
    this.simulated.set(true);
    this.simProgress.set(clamped);
  }

  exitSimulation(): void {
    this.clearSimTimer();
    this.highWaterLegIndex = 0;
    this.highWaterAlongM = 0;
    this.lastAnnouncedKey = '';
    this.simulated.set(false);
    this.simPlaying.set(false);
    this.simProgress.set(0);
    this.geo.startWatching();
  }

  private ensureSimTimer(): void {
    this.clearSimTimer();
    const stepPerTick = 0.25 / SIM_TOTAL_SECONDS;
    this.simTimer = setInterval(() => {
      if (!this.simPlaying()) return;
      const next = this.simProgress() + stepPerTick;
      if (next >= 1) {
        this.simProgress.set(1);
        this.simPlaying.set(false);
        this.clearSimTimer();
      } else {
        this.simProgress.set(next);
      }
    }, 250);
  }

  private clearSimTimer(): void {
    if (this.simTimer !== null) {
      clearInterval(this.simTimer);
      this.simTimer = null;
    }
  }

  private stopTimers(): void {
    this.clearSimTimer();
    if (this.clockTimer !== null) {
      clearInterval(this.clockTimer);
      this.clockTimer = null;
    }
  }

  private computeSimulatedPosition(progress: number): GoPosition | null {
    const preps = this.preparedLegs();
    if (preps.length === 0 || this.simSegments.length === 0) return null;

    const clamped = Math.max(0, Math.min(1, progress));
    let seg = this.simSegments[this.simSegments.length - 1];
    for (const s of this.simSegments) {
      if (clamped >= s.startRatio && clamped <= s.endRatio) {
        seg = s;
        break;
      }
    }
    const prep = preps[seg.legIndex];
    const span = Math.max(1e-6, seg.endRatio - seg.startRatio);
    const localRatio = Math.max(0, Math.min(1, (clamped - seg.startRatio) / span));
    const along = localRatio * prep.totalM;
    const interp = interpolateOnPolyline(prep.points, prep.cumDistM, along);

    return {
      lat: interp.point[0],
      lon: interp.point[1],
      accuracyM: 12,
      headingDeg: interp.headingDeg,
      speedMps: prep.isActiveTransport ? WALK_SPEED_MPS : 11.5,
      simulated: true,
    };
  }

  private evaluateSnapshot(
    itinerary: Itinerary,
    preps: PreparedLeg[],
    pos: GoPosition | null,
    nowMs: number,
    isSim: boolean,
    isPlaying: boolean,
    simProg: number,
  ): GoSnapshot {
    const legCount = preps.length;
    const zeroProgresses = preps.map(() => 0);

    if (legCount === 0) {
      return {
        active: true,
        phase: 'arrived',
        urgency: 'success',
        turnDirection: 'arrive',
        position: pos,
        snappedPoint: null,
        targetPoint: null,
        targetLabel: null,
        activeLegIndex: 0,
        activeLeg: null,
        legProgressRatio: 1,
        overallProgressRatio: 1,
        legProgresses: [],
        headline: 'You have arrived',
        detail: itinerary.summaryTitle,
        distanceToActionM: 0,
        remainingDurationSec: 0,
        etaIso: new Date(nowMs).toISOString(),
        stopsRemaining: null,
        activeStops: [],
        nextPreview: null,
        offRoute: false,
        offRouteDistanceM: 0,
        farFromRoute: false,
        distanceToStartM: 0,
        bearingToTargetDeg: null,
        announcementKey: 'arrived-empty',
        announcementText: null,
        simulated: isSim,
        simPlaying: isPlaying,
        simProgress: simProg,
      };
    }

    const firstLeg = preps[0];
    const lastLeg = preps[legCount - 1];

    if (!pos) {
      const startStop = firstLeg.leg.from;
      const geoStatus = this.geo.state().status;
      const detail =
        geoStatus === 'denied' || geoStatus === 'unavailable'
          ? 'Location access is unavailable. Retry GPS or simulate this trip.'
          : `Acquiring GPS fix near ${startStop.name}…`;

      return {
        active: true,
        phase: 'locating',
        urgency: 'normal',
        turnDirection: firstLeg.isActiveTransport ? 'straight' : 'board',
        position: null,
        snappedPoint: null,
        targetPoint: [startStop.lat, startStop.lon],
        targetLabel: startStop.name,
        activeLegIndex: 0,
        activeLeg: firstLeg.leg,
        legProgressRatio: 0,
        overallProgressRatio: 0,
        legProgresses: zeroProgresses,
        headline:
          geoStatus === 'denied' || geoStatus === 'unavailable'
            ? 'GPS unavailable'
            : 'Locating your position…',
        detail,
        distanceToActionM: null,
        remainingDurationSec: itinerary.totalDurationSec,
        etaIso: new Date(nowMs + itinerary.totalDurationSec * 1000).toISOString(),
        stopsRemaining: firstLeg.isActiveTransport ? null : firstLeg.stops.length - 1,
        activeStops: firstLeg.isActiveTransport ? [] : this.buildStopStatuses(firstLeg, 0, 1),
        nextPreview: buildNextPreview(itinerary, 0),
        offRoute: false,
        offRouteDistanceM: 0,
        farFromRoute: false,
        distanceToStartM: null,
        bearingToTargetDeg: null,
        announcementKey: '',
        announcementText: null,
        simulated: isSim,
        simPlaying: isPlaying,
        simProgress: simProg,
      };
    }

    const projections = preps.map((p) =>
      projectPointOnPolyline(pos.lat, pos.lon, p.points, p.cumDistM),
    );
    const distToStartM = haversineM(
      pos.lat,
      pos.lon,
      firstLeg.leg.from.lat,
      firstLeg.leg.from.lon,
    );
    const distToFinalM = haversineM(
      pos.lat,
      pos.lon,
      lastLeg.leg.to.lat,
      lastLeg.leg.to.lon,
    );

    let bestLegIdx = 0;
    let bestScore = Number.POSITIVE_INFINITY;
    const minSearchIdx = isSim ? 0 : Math.max(0, this.highWaterLegIndex - 1);

    if (isSim && this.simSegments.length > 0) {
      for (const s of this.simSegments) {
        if (simProg >= s.startRatio && simProg <= s.endRatio) {
          bestLegIdx = s.legIndex;
          break;
        }
      }
      if (simProg >= 1) {
        bestLegIdx = legCount - 1;
      }
    } else {
      for (let i = minSearchIdx; i < legCount; i++) {
        const proj = projections[i];
        const backtrackPenalty = i < this.highWaterLegIndex ? 140 : 0;
        const leapPenalty = i > this.highWaterLegIndex + 1 ? 180 : 0;
        const score = proj.crossTrackM + backtrackPenalty + leapPenalty;
        if (score < bestScore) {
          bestScore = score;
          bestLegIdx = i;
        }
      }
    }

    const activePrep = preps[bestLegIdx];
    const activeProj = projections[bestLegIdx];
    const farFromRoute = !isSim && activeProj.crossTrackM > 10_000 && distToStartM > 10_000;

    if (
      !isSim &&
      bestLegIdx === 0 &&
      this.highWaterLegIndex === 0 &&
      distToStartM > 130 &&
      activeProj.crossTrackM > 85
    ) {
      const startStop = firstLeg.leg.from;
      const bear = bearingDeg(pos.lat, pos.lon, startStop.lat, startStop.lon);
      const cardinal = compassCardinal(bear);
      const walkSec = Math.round(distToStartM / WALK_SPEED_MPS);
      const totalRemSec = itinerary.totalDurationSec + (farFromRoute ? 0 : walkSec);
      const headline = farFromRoute
        ? `Far from ${startStop.name}`
        : `Head ${cardinal} to ${startStop.name}`;
      const detail = farFromRoute
        ? `${formatDistanceShort(distToStartM)} away · Preview live guidance with Simulate`
        : `${formatDistanceShort(distToStartM)} away · ~${Math.max(1, Math.round(walkSec / 60))} min walk · Dep. ${formatClock(startStop.timeIso)}`;

      return {
        active: true,
        phase: 'approaching_start',
        urgency: 'normal',
        turnDirection: 'straight',
        position: pos,
        snappedPoint: [startStop.lat, startStop.lon],
        targetPoint: [startStop.lat, startStop.lon],
        targetLabel: startStop.name,
        activeLegIndex: 0,
        activeLeg: firstLeg.leg,
        legProgressRatio: 0,
        overallProgressRatio: 0,
        legProgresses: zeroProgresses,
        headline,
        detail,
        distanceToActionM: Math.round(distToStartM),
        remainingDurationSec: totalRemSec,
        etaIso: new Date(nowMs + totalRemSec * 1000).toISOString(),
        stopsRemaining: firstLeg.isActiveTransport ? null : firstLeg.stops.length - 1,
        activeStops: firstLeg.isActiveTransport ? [] : this.buildStopStatuses(firstLeg, 0, 1),
        nextPreview: buildNextPreview(itinerary, 0),
        offRoute: false,
        offRouteDistanceM: Math.round(activeProj.crossTrackM),
        farFromRoute,
        distanceToStartM: Math.round(distToStartM),
        bearingToTargetDeg: bear,
        announcementKey: farFromRoute ? '' : `approach-${startStop.name}`,
        announcementText: farFromRoute
          ? null
          : `Head ${cardinal} toward ${startStop.name}, ${formatDistanceShort(distToStartM)} away.`,
        simulated: isSim,
        simPlaying: isPlaying,
        simProgress: simProg,
      };
    }

    const reachedFinal =
      bestLegIdx === legCount - 1 &&
      ((isSim && simProg >= 0.992) ||
        (distToFinalM <= 45 && activeProj.alongM >= Math.max(0, activePrep.totalM - 80)));

    if (reachedFinal) {
      const dest = lastLeg.leg.to;
      return {
        active: true,
        phase: 'arrived',
        urgency: 'success',
        turnDirection: 'arrive',
        position: pos,
        snappedPoint: [dest.lat, dest.lon],
        targetPoint: [dest.lat, dest.lon],
        targetLabel: dest.name,
        activeLegIndex: legCount - 1,
        activeLeg: lastLeg.leg,
        legProgressRatio: 1,
        overallProgressRatio: 1,
        legProgresses: preps.map(() => 1),
        headline: `Arrived at ${dest.name}`,
        detail: 'You have reached your destination.',
        distanceToActionM: Math.round(distToFinalM),
        remainingDurationSec: 0,
        etaIso: new Date(nowMs).toISOString(),
        stopsRemaining: 0,
        activeStops: [],
        nextPreview: null,
        offRoute: false,
        offRouteDistanceM: 0,
        farFromRoute: false,
        distanceToStartM: Math.round(distToStartM),
        bearingToTargetDeg: null,
        announcementKey: `arrived-${dest.name}`,
        announcementText: `You have arrived at ${dest.name}.`,
        simulated: isSim,
        simPlaying: isPlaying,
        simProgress: simProg,
      };
    }

    const legRatio =
      activePrep.totalM > 1
        ? Math.max(0, Math.min(1, activeProj.alongM / activePrep.totalM))
        : 0;
    const legProgresses = preps.map((_, idx) => {
      if (idx < bestLegIdx) return 1;
      if (idx > bestLegIdx) return 0;
      return legRatio;
    });

    const totalItineraryDur = Math.max(1, itinerary.totalDurationSec);
    let completedDur = 0;
    for (let i = 0; i < bestLegIdx; i++) {
      completedDur += preps[i].leg.durationSec;
    }
    const activeRemainingSec = activePrep.isActiveTransport
      ? Math.round(
          Math.max(0, activePrep.totalM - activeProj.alongM) /
            (activePrep.leg.mode === 'shared_bike' ? BIKE_SPEED_MPS : WALK_SPEED_MPS),
        )
      : Math.round(activePrep.leg.durationSec * (1 - legRatio));
    let futureDur = 0;
    for (let i = bestLegIdx + 1; i < legCount; i++) {
      futureDur += preps[i].leg.durationSec;
    }
    const remainingDurationSec = Math.max(15, activeRemainingSec + futureDur);
    const overallProgressRatio = Math.max(
      0,
      Math.min(
        0.99,
        (completedDur + activePrep.leg.durationSec * legRatio) / totalItineraryDur,
      ),
    );
    const etaIso = new Date(nowMs + remainingDurationSec * 1000).toISOString();

    const offRouteThreshold = activePrep.isActiveTransport ? 130 : 380;
    const offRoute = !isSim && activeProj.crossTrackM > offRouteThreshold;

    const nextPreview = buildNextPreview(itinerary, bestLegIdx);
    const distToLegFrom = haversineM(
      pos.lat,
      pos.lon,
      activePrep.leg.from.lat,
      activePrep.leg.from.lon,
    );
    const distToLegTo = haversineM(
      pos.lat,
      pos.lon,
      activePrep.leg.to.lat,
      activePrep.leg.to.lon,
    );

    if (activePrep.leg.mode === 'airport_process') {
      const targetPt: [number, number] = [activePrep.leg.to.lat, activePrep.leg.to.lon];
      const gateStr = activePrep.leg.to.platform ? ` · ${activePrep.leg.to.platform}` : '';
      const headline = `${activePrep.leg.headsign || activePrep.leg.modeLabel}${gateStr}`;
      const detail = activePrep.leg.notes
        ? `${activePrep.leg.notes} · Target ${formatClock(activePrep.leg.to.timeIso)}`
        : `Proceed to ${activePrep.leg.to.name} by ${formatClock(activePrep.leg.to.timeIso)}`;
      return {
        active: true,
        phase: 'boarding',
        urgency: 'attention',
        turnDirection: 'board',
        position: pos,
        snappedPoint: activeProj.point,
        targetPoint: targetPt,
        targetLabel: activePrep.leg.to.name,
        activeLegIndex: bestLegIdx,
        activeLeg: activePrep.leg,
        legProgressRatio: legRatio,
        overallProgressRatio,
        legProgresses,
        headline,
        detail,
        distanceToActionM: Math.round(distToLegTo),
        remainingDurationSec,
        etaIso,
        stopsRemaining: null,
        activeStops: [],
        nextPreview,
        offRoute: false,
        offRouteDistanceM: 0,
        farFromRoute: false,
        distanceToStartM: Math.round(distToStartM),
        bearingToTargetDeg: bearingDeg(pos.lat, pos.lon, targetPt[0], targetPt[1]),
        announcementKey: `airport-process-${bestLegIdx}`,
        announcementText: `${headline}. ${activePrep.leg.notes ?? ''}`.trim(),
        simulated: isSim,
        simPlaying: isPlaying,
        simProgress: simProg,
      };
    }

    if (activePrep.leg.mode === 'flight') {
      const fm = activePrep.leg.flightMeta;
      const targetPt: [number, number] = [activePrep.leg.to.lat, activePrep.leg.to.lon];
      const label = activePrep.leg.lineShortName || 'Flight';
      const arrName = fm ? `${fm.arrivalIata}` : activePrep.leg.to.name;
      const gateNote = fm?.arrivalGate ? ` · Gate ${fm.arrivalGate}` : '';
      const headline = `In flight ${label} to ${arrName}`;
      const detail = `Landing ${formatClock(activePrep.leg.to.timeIso)}${gateNote} · ${formatDistanceShort(Math.max(0, activePrep.totalM - activeProj.alongM))} remaining`;
      return {
        active: true,
        phase: 'riding',
        urgency: 'normal',
        turnDirection: 'ride',
        position: pos,
        snappedPoint: activeProj.point,
        targetPoint: targetPt,
        targetLabel: activePrep.leg.to.name,
        activeLegIndex: bestLegIdx,
        activeLeg: activePrep.leg,
        legProgressRatio: legRatio,
        overallProgressRatio,
        legProgresses,
        headline,
        detail,
        distanceToActionM: Math.round(Math.max(0, activePrep.totalM - activeProj.alongM)),
        remainingDurationSec,
        etaIso,
        stopsRemaining: 1,
        activeStops: [],
        nextPreview,
        offRoute: false,
        offRouteDistanceM: 0,
        farFromRoute: false,
        distanceToStartM: Math.round(distToStartM),
        bearingToTargetDeg: bearingDeg(pos.lat, pos.lon, targetPt[0], targetPt[1]),
        announcementKey: `flight-${bestLegIdx}`,
        announcementText: `${headline}. Scheduled arrival at ${formatClock(activePrep.leg.to.timeIso)}.`,
        simulated: isSim,
        simPlaying: isPlaying,
        simProgress: simProg,
      };
    }

    if (activePrep.isActiveTransport) {
      const remM = Math.max(0, activePrep.totalM - activeProj.alongM);
      const isBike = activePrep.leg.mode === 'shared_bike';
      const verb = isBike ? 'Cycle' : 'Walk';
      const nextLeg = itinerary.legs[bestLegIdx + 1];

      if (remM <= 45 && nextLeg && nextLeg.mode !== 'walk' && nextLeg.mode !== 'shared_bike') {
        const lineName = nextLeg.lineShortName || nextLeg.modeLabel;
        const pl = nextLeg.from.platform ? ` · ${nextLeg.from.platform}` : '';
        return {
          active: true,
          phase: 'boarding',
          urgency: 'attention',
          turnDirection: 'board',
          position: pos,
          snappedPoint: activeProj.point,
          targetPoint: [nextLeg.from.lat, nextLeg.from.lon],
          targetLabel: nextLeg.from.name,
          activeLegIndex: bestLegIdx,
          activeLeg: activePrep.leg,
          legProgressRatio: legRatio,
          overallProgressRatio,
          legProgresses,
          headline: `Board ${lineName}`,
          detail: `At ${nextLeg.from.name}${pl}${nextLeg.headsign ? ' · towards ' + nextLeg.headsign : ''}`,
          distanceToActionM: Math.round(remM),
          remainingDurationSec,
          etaIso,
          stopsRemaining: null,
          activeStops: [],
          nextPreview,
          offRoute,
          offRouteDistanceM: Math.round(activeProj.crossTrackM),
          farFromRoute: false,
          distanceToStartM: Math.round(distToStartM),
          bearingToTargetDeg: bearingDeg(pos.lat, pos.lon, nextLeg.from.lat, nextLeg.from.lon),
          announcementKey: `board-after-walk-${nextLeg.id}`,
          announcementText: `Board ${lineName} at ${nextLeg.from.name}${nextLeg.from.platform ? ', ' + nextLeg.from.platform : ''}.`,
          simulated: isSim,
          simPlaying: isPlaying,
          simProgress: simProg,
        };
      }

      const turn = detectNextTurn(activePrep, activeProj.alongM);
      const targetPt: [number, number] = turn
        ? interpolateOnPolyline(
            activePrep.points,
            activePrep.cumDistM,
            activeProj.alongM + turn.distanceM,
          ).point
        : [activePrep.leg.to.lat, activePrep.leg.to.lon];
      const bear = bearingDeg(pos.lat, pos.lon, targetPt[0], targetPt[1]);

      let headline: string;
      let detail: string;
      let turnDir: TurnDirection;
      let distAction: number;
      let annKey: string;
      let annText: string;

      if (turn) {
        turnDir = turn.direction;
        distAction = Math.round(turn.distanceM);
        headline = `${turn.label} in ${formatDistanceShort(turn.distanceM)}`;
        detail = `${verb} ${formatDistanceShort(remM)} to ${activePrep.leg.to.name}`;
        annKey = `turn-${bestLegIdx}-${turn.direction}-${Math.round((activeProj.alongM + turn.distanceM) / 40)}`;
        annText = `In ${formatDistanceShort(turn.distanceM)}, ${turn.label.toLowerCase()} toward ${activePrep.leg.to.name}.`;
      } else {
        turnDir = 'straight';
        distAction = Math.round(remM);
        headline = `${verb} ${formatDistanceShort(remM)} to ${activePrep.leg.to.name}`;
        const minsLeft = Math.max(1, Math.round(activeRemainingSec / 60));
        detail = `Continue straight · ~${minsLeft} min${activePrep.leg.to.platform ? ' · ' + activePrep.leg.to.platform : ''}`;
        annKey = `straight-${bestLegIdx}`;
        annText = `${verb} straight ${formatDistanceShort(remM)} to ${activePrep.leg.to.name}.`;
      }

      return {
        active: true,
        phase: 'walking',
        urgency: offRoute ? 'attention' : 'normal',
        turnDirection: turnDir,
        position: pos,
        snappedPoint: activeProj.point,
        targetPoint: targetPt,
        targetLabel: activePrep.leg.to.name,
        activeLegIndex: bestLegIdx,
        activeLeg: activePrep.leg,
        legProgressRatio: legRatio,
        overallProgressRatio,
        legProgresses,
        headline,
        detail,
        distanceToActionM: distAction,
        remainingDurationSec,
        etaIso,
        stopsRemaining: null,
        activeStops: [],
        nextPreview,
        offRoute,
        offRouteDistanceM: Math.round(activeProj.crossTrackM),
        farFromRoute: false,
        distanceToStartM: Math.round(distToStartM),
        bearingToTargetDeg: bear,
        announcementKey: annKey,
        announcementText: annText,
        simulated: isSim,
        simPlaying: isPlaying,
        simProgress: simProg,
      };
    }

    const lineName = activePrep.leg.lineShortName || activePrep.leg.modeLabel;
    const isBoardingPhase =
      activeProj.alongM < Math.min(95, activePrep.totalM * 0.12) &&
      distToLegFrom <= 120;

    if (isBoardingPhase) {
      const pl = activePrep.leg.from.platform ? ` · ${activePrep.leg.from.platform}` : '';
      const head = activePrep.leg.headsign ? ` towards ${activePrep.leg.headsign}` : '';
      const depTime = formatClock(activePrep.leg.from.timeIso);
      const isTransferBoard = bestLegIdx > 0;
      const phase: GoPhase = isTransferBoard ? 'transfer' : 'boarding';
      const headline = isTransferBoard
        ? `Transfer to ${lineName}`
        : `Board ${lineName}`;
      const detail = `${activePrep.leg.from.name}${pl}${head} · Dep. ${depTime}`;

      return {
        active: true,
        phase,
        urgency: 'attention',
        turnDirection: isTransferBoard ? 'transfer' : 'board',
        position: pos,
        snappedPoint: activeProj.point,
        targetPoint: [activePrep.leg.from.lat, activePrep.leg.from.lon],
        targetLabel: activePrep.leg.from.name,
        activeLegIndex: bestLegIdx,
        activeLeg: activePrep.leg,
        legProgressRatio: legRatio,
        overallProgressRatio,
        legProgresses,
        headline,
        detail,
        distanceToActionM: Math.round(distToLegFrom),
        remainingDurationSec,
        etaIso,
        stopsRemaining: activePrep.stops.length - 1,
        activeStops: this.buildStopStatuses(activePrep, 0, 1),
        nextPreview,
        offRoute,
        offRouteDistanceM: Math.round(activeProj.crossTrackM),
        farFromRoute: false,
        distanceToStartM: Math.round(distToStartM),
        bearingToTargetDeg: bearingDeg(
          pos.lat,
          pos.lon,
          activePrep.leg.from.lat,
          activePrep.leg.from.lon,
        ),
        announcementKey: `board-${activePrep.leg.id}`,
        announcementText: `${headline} at ${activePrep.leg.from.name}${activePrep.leg.from.platform ? ', ' + activePrep.leg.from.platform : ''}.`,
        simulated: isSim,
        simPlaying: isPlaying,
        simProgress: simProg,
      };
    }

    const totalStops = activePrep.stops.length;
    let passedIdx = 0;
    for (let i = 1; i < totalStops - 1; i++) {
      if (activeProj.alongM >= activePrep.stopAlongM[i] - 75) {
        passedIdx = i;
      }
    }
    const nextStopIdx = Math.min(totalStops - 1, passedIdx + 1);
    const nextStop = activePrep.stops[nextStopIdx];
    const alightStop = activePrep.stops[totalStops - 1];
    const stopsRemaining = Math.max(1, totalStops - 1 - passedIdx);
    const distToNextStopM = haversineM(pos.lat, pos.lon, nextStop.lat, nextStop.lon);

    const isApproachingAlight =
      stopsRemaining === 1 || distToLegTo <= 420;
    const isNearTransfer =
      distToLegTo <= 110 && bestLegIdx < legCount - 1;

    let phase: GoPhase = 'riding';
    let urgency: GoUrgency = 'normal';
    let turnDir: TurnDirection = 'ride';
    let headline: string;
    let detail: string;
    let annKey: string;
    let annText: string;

    if (isNearTransfer) {
      phase = 'transfer';
      urgency = 'alert';
      turnDir = 'transfer';
      headline = `Get off now at ${alightStop.name}`;
      detail = nextPreview
        ? `Next: ${nextPreview.title}`
        : `Alight at ${alightStop.name}`;
      annKey = `alight-now-${activePrep.leg.id}`;
      annText = `Get off now at ${alightStop.name}.`;
    } else if (isApproachingAlight) {
      urgency = 'alert';
      headline = `Get off at next stop`;
      detail = `${alightStop.name} · ${formatDistanceShort(distToLegTo)} ahead${alightStop.platform ? ' · ' + alightStop.platform : ''}`;
      annKey = `alight-next-${activePrep.leg.id}`;
      annText = `Get off at the next stop, ${alightStop.name}.`;
    } else if (stopsRemaining === 2) {
      urgency = 'attention';
      headline = `Get ready · 2 stops to ${alightStop.name}`;
      detail = `Next stop: ${nextStop.name} (${formatDistanceShort(distToNextStopM)})`;
      annKey = `alight-2-${activePrep.leg.id}`;
      annText = `Get ready. Two stops remaining until ${alightStop.name}.`;
    } else {
      headline = `Ride ${lineName} · ${stopsRemaining} stops left`;
      detail = `Next: ${nextStop.name} · Alight at ${alightStop.name} (${formatClock(alightStop.timeIso)})`;
      annKey = `ride-${activePrep.leg.id}-s${passedIdx}`;
      annText =
        passedIdx === 0
          ? `Riding ${lineName}. ${stopsRemaining} stops until ${alightStop.name}.`
          : '';
    }

    return {
      active: true,
      phase,
      urgency,
      turnDirection: turnDir,
      position: pos,
      snappedPoint: activeProj.point,
      targetPoint: isApproachingAlight
        ? [alightStop.lat, alightStop.lon]
        : [nextStop.lat, nextStop.lon],
      targetLabel: isApproachingAlight ? alightStop.name : nextStop.name,
      activeLegIndex: bestLegIdx,
      activeLeg: activePrep.leg,
      legProgressRatio: legRatio,
      overallProgressRatio,
      legProgresses,
      headline,
      detail,
      distanceToActionM: Math.round(isApproachingAlight ? distToLegTo : distToNextStopM),
      remainingDurationSec,
      etaIso,
      stopsRemaining,
      activeStops: this.buildStopStatuses(activePrep, passedIdx, nextStopIdx),
      nextPreview,
      offRoute,
      offRouteDistanceM: Math.round(activeProj.crossTrackM),
      farFromRoute: false,
      distanceToStartM: Math.round(distToStartM),
      bearingToTargetDeg: bearingDeg(pos.lat, pos.lon, nextStop.lat, nextStop.lon),
      announcementKey: annKey,
      announcementText: annText || null,
      simulated: isSim,
      simPlaying: isPlaying,
      simProgress: simProg,
    };
  }

  private buildStopStatuses(
    prep: PreparedLeg,
    passedIdx: number,
    nextIdx: number,
  ): GoStopStatus[] {
    const lastIdx = prep.stops.length - 1;
    return prep.stops.map((s, idx) => {
      let state: GoStopStatus['state'];
      if (idx === lastIdx) {
        state = 'alight';
      } else if (idx <= passedIdx) {
        state = 'passed';
      } else if (idx === nextIdx) {
        state = 'next';
      } else {
        state = 'upcoming';
      }
      return {
        name: s.name,
        lat: s.lat,
        lon: s.lon,
        timeIso: s.timeIso,
        platform: s.platform,
        state,
      };
    });
  }

  private triggerAlerts(text: string, urgency: GoUrgency): void {
    if (!this.audioEnabled()) return;
    if (
      typeof navigator !== 'undefined' &&
      'vibrate' in navigator &&
      (urgency === 'alert' || urgency === 'attention' || urgency === 'success')
    ) {
      try {
        navigator.vibrate(urgency === 'alert' ? [120, 60, 120] : [80]);
      } catch {
      }
    }
    if (typeof window !== 'undefined' && 'speechSynthesis' in window) {
      try {
        window.speechSynthesis.cancel();
        const utter = new SpeechSynthesisUtterance(text);
        utter.rate = 1.02;
        window.speechSynthesis.speak(utter);
      } catch {
      }
    }
  }

  private async acquireWakeLock(): Promise<void> {
    if (typeof navigator === 'undefined') return;
    const nav = navigator as Navigator & {
      wakeLock?: { request(type: 'screen'): Promise<WakeLockSentinelLike> };
    };
    if (!nav.wakeLock) return;
    try {
      this.wakeLock = await nav.wakeLock.request('screen');
    } catch {
      this.wakeLock = null;
    }
  }

  private async releaseWakeLock(): Promise<void> {
    if (!this.wakeLock) return;
    try {
      await this.wakeLock.release();
    } catch {
    }
    this.wakeLock = null;
  }
}
