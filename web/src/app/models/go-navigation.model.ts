import { LegMode, TripLeg } from './routing.model';

export type GoPhase =
  | 'locating'
  | 'approaching_start'
  | 'walking'
  | 'boarding'
  | 'riding'
  | 'transfer'
  | 'arrived';

export type GoUrgency = 'normal' | 'attention' | 'alert' | 'success';

export type TurnDirection =
  | 'straight'
  | 'slight_left'
  | 'left'
  | 'sharp_left'
  | 'slight_right'
  | 'right'
  | 'sharp_right'
  | 'arrive'
  | 'board'
  | 'ride'
  | 'transfer';

export interface GoPosition {
  lat: number;
  lon: number;
  accuracyM?: number;
  headingDeg?: number | null;
  speedMps?: number | null;
  simulated: boolean;
}

export interface GoStopStatus {
  name: string;
  lat: number;
  lon: number;
  timeIso: string;
  platform?: string;
  state: 'passed' | 'next' | 'upcoming' | 'alight';
}

export interface GoNextPreview {
  title: string;
  subtitle: string;
  mode: LegMode;
  lineShortName?: string;
  color: string;
}

export interface GoSnapshot {
  active: boolean;
  phase: GoPhase;
  urgency: GoUrgency;
  turnDirection: TurnDirection;
  position: GoPosition | null;
  snappedPoint: [number, number] | null;
  targetPoint: [number, number] | null;
  targetLabel: string | null;
  activeLegIndex: number;
  activeLeg: TripLeg | null;
  legProgressRatio: number;
  overallProgressRatio: number;
  legProgresses: number[];
  headline: string;
  detail: string;
  distanceToActionM: number | null;
  remainingDurationSec: number;
  etaIso: string;
  stopsRemaining: number | null;
  activeStops: GoStopStatus[];
  nextPreview: GoNextPreview | null;
  offRoute: boolean;
  offRouteDistanceM: number;
  farFromRoute: boolean;
  distanceToStartM: number | null;
  bearingToTargetDeg: number | null;
  announcementKey: string;
  announcementText: string | null;
  simulated: boolean;
  simPlaying: boolean;
  simProgress: number;
}
