import {
  Component,
  OnDestroy,
  OnInit,
  computed,
  effect,
  inject,
  signal,
  untracked,
} from '@angular/core';
import { Subscription } from 'rxjs';
import {
  SbbMiniButton,
  SbbTransparentButton,
} from '@sbb-esta/lyne-angular/button';
import { SbbChipLabel } from '@sbb-esta/lyne-angular/chip-label';
import { SbbClock } from '@sbb-esta/lyne-angular/clock';
import { SbbDivider } from '@sbb-esta/lyne-angular/divider';
import { SbbIcon } from '@sbb-esta/lyne-angular/icon';
import { SbbLoadingIndicator } from '@sbb-esta/lyne-angular/loading-indicator';
import { SbbNotification } from '@sbb-esta/lyne-angular/notification';
import {
  SbbPearlChain,
  SbbPearlChainNode,
} from '@sbb-esta/lyne-angular/pearl-chain';
import { LocationAutocompleteComponent } from './components/location-autocomplete/location-autocomplete';
import { TripMapComponent } from './components/trip-map/trip-map';
import { TripSummaryPanelComponent } from './components/trip-summary-panel/trip-summary-panel';
import { SelectedPlace } from './models/location.model';
import { Itinerary, LegMode, RouteQueryResponse } from './models/routing.model';
import { GeolocationService } from './services/geolocation.service';
import { LocationIndexService } from './services/location-index.service';
import { RoutingService } from './services/routing.service';

interface PearlNodeSpec {
  key: string;
  type: 'start' | 'stop' | 'end';
  walk: 'arrival' | 'departure' | null;
  arrival: string | null;
  departure: string | null;
}

function currentLocalDateInput(): string {
  const now = new Date();
  const y = String(now.getFullYear());
  const mo = String(now.getMonth() + 1).padStart(2, '0');
  const da = String(now.getDate()).padStart(2, '0');
  return `${y}-${mo}-${da}`;
}

function currentLocalTimeInput(): string {
  const now = new Date();
  const hh = String(now.getHours()).padStart(2, '0');
  const mm = String(now.getMinutes()).padStart(2, '0');
  return `${hh}:${mm}`;
}

function formatZoneOffset(date: Date, timeZone: string): string {
  const parts = new Intl.DateTimeFormat('en-US', {
    timeZone,
    timeZoneName: 'shortOffset',
  }).formatToParts(date);
  const raw = parts.find((p) => p.type === 'timeZoneName')?.value ?? 'GMT';
  const m = /^GMT([+-])(\d{1,2})(?::?(\d{2}))?$/.exec(raw);
  if (!m) {
    return timeZone === 'America/Toronto' ? '-05:00' : '+01:00';
  }
  return `${m[1]}${m[2].padStart(2, '0')}:${(m[3] ?? '00').padStart(2, '0')}`;
}

function dateTimeInputToIso(ymd: string, hhmm: string, originLon: number): string {
  const tz = originLon < -20 ? 'America/Toronto' : 'Europe/Zurich';
  const dateMatch = /^(\d{4})-(\d{2})-(\d{2})$/.exec(ymd);
  let y: string;
  let mo: string;
  let da: string;
  let refDate = new Date();
  if (dateMatch) {
    y = dateMatch[1];
    mo = dateMatch[2];
    da = dateMatch[3];
    refDate = new Date(Number(y), Number(mo) - 1, Number(da), 12, 0, 0);
  } else {
    const dateParts = new Intl.DateTimeFormat('en-CA', {
      timeZone: tz,
      year: 'numeric',
      month: '2-digit',
      day: '2-digit',
    }).formatToParts(refDate);
    y = dateParts.find((p) => p.type === 'year')?.value ?? '2026';
    mo = dateParts.find((p) => p.type === 'month')?.value ?? '12';
    da = dateParts.find((p) => p.type === 'day')?.value ?? '28';
  }
  const [hStr, mStr] = hhmm.split(':');
  const h = Number(hStr);
  const m = Number(mStr);
  const hh = Number.isNaN(h) ? '08' : String(h).padStart(2, '0');
  const mm = Number.isNaN(m) ? '30' : String(m).padStart(2, '0');
  const offset = formatZoneOffset(refDate, tz);
  return `${y}-${mo}-${da}T${hh}:${mm}:00${offset}`;
}

function formatReadableDate(ymd: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(ymd);
  if (!m) return ymd;
  const dt = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
  if (Number.isNaN(dt.getTime())) return ymd;
  const now = new Date();
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const diffDays = Math.round((dt.getTime() - today.getTime()) / 86400000);
  const formatted = dt.toLocaleDateString('en-US', {
    weekday: 'short',
    month: 'short',
    day: 'numeric',
  });
  if (diffDays === 0) return `Today · ${formatted}`;
  if (diffDays === 1) return `Tomorrow · ${formatted}`;
  return formatted;
}

@Component({
  selector: 'app-root',
  standalone: true,
  imports: [
    LocationAutocompleteComponent,
    TripMapComponent,
    TripSummaryPanelComponent,
    SbbClock,
    SbbMiniButton,
    SbbTransparentButton,
    SbbChipLabel,
    SbbIcon,
    SbbDivider,
    SbbNotification,
    SbbLoadingIndicator,
    SbbPearlChain,
    SbbPearlChainNode,
  ],
  templateUrl: './app.html',
  styleUrl: './app.css',
})
export class App implements OnInit, OnDestroy {
  private readonly geo = inject(GeolocationService);
  private readonly locationIndex = inject(LocationIndexService);
  private readonly routing = inject(RoutingService);

  readonly geoState = this.geo.state;
  readonly stationsLoaded = this.locationIndex.loaded;
  readonly totalStations = this.locationIndex.totalCount;

  readonly origin = signal<SelectedPlace | null>(null);
  readonly destination = signal<SelectedPlace | null>(null);
  readonly departureDate = signal<string>(currentLocalDateInput());
  readonly departureTime = signal<string>(currentLocalTimeInput());
  readonly departureDateLabel = computed(() =>
    formatReadableDate(this.departureDate()),
  );

  readonly isRouting = signal<boolean>(false);
  readonly routingError = signal<string | null>(null);
  readonly routeResponse = signal<RouteQueryResponse | null>(null);
  readonly selectedItineraryId = signal<string | null>(null);
  readonly focusedLegId = signal<string | null>(null);
  readonly panelView = signal<'planner' | 'details'>('planner');
  readonly panelCollapsed = signal<boolean>(false);
  readonly isMobilePortrait = signal<boolean>(false);
  readonly sheetTall = signal<boolean>(false);

  private userModifiedOrigin = false;
  private pendingGpsTarget: 'origin' | 'destination' | null = null;
  private routeSub: Subscription | null = null;
  private mobileMq: MediaQueryList | null = null;
  private readonly onMobileMqChange = (e: MediaQueryListEvent): void => {
    this.isMobilePortrait.set(e.matches);
    if (!e.matches) {
      this.sheetTall.set(false);
    }
  };

  readonly itineraries = computed<Itinerary[]>(
    () => this.routeResponse()?.itineraries ?? [],
  );

  readonly selectedItinerary = computed<Itinerary | null>(() => {
    const id = this.selectedItineraryId();
    if (!id) return null;
    return this.itineraries().find((it) => it.id === id) ?? null;
  });

  readonly canSwap = computed(
    () => this.origin() !== null || this.destination() !== null,
  );

  constructor() {

    effect(() => {
      const g = this.geoState();
      const loaded = this.locationIndex.loaded();
      if (g.status !== 'granted' || g.lat === undefined || g.lon === undefined) {
        return;
      }

      const nearest = loaded
        ? this.locationIndex.findNearestStation(g.lat, g.lon, 50000)
        : null;

      const currentPlace: SelectedPlace = {
        kind: 'current_location',
        label: 'Current Location',
        subtitle: nearest
          ? `Near ${nearest.station.name} (${
              (nearest.distanceM ?? 0) < 1000
                ? `${nearest.distanceM} m`
                : `${((nearest.distanceM ?? 0) / 1000).toFixed(1)} km`
            })`
          : `${g.lat.toFixed(4)}, ${g.lon.toFixed(4)}`,
        lat: g.lat,
        lon: g.lon,
      };

      if (this.pendingGpsTarget === 'destination') {
        this.pendingGpsTarget = null;
        this.destination.set(currentPlace);
        return;
      }

      const curOrig = untracked(() => this.origin());
      if (
        this.pendingGpsTarget === 'origin' ||
        (!this.userModifiedOrigin &&
          (curOrig === null || curOrig.kind === 'current_location'))
      ) {
        this.pendingGpsTarget = null;
        if (
          curOrig &&
          curOrig.kind === 'current_location' &&
          curOrig.lat === currentPlace.lat &&
          curOrig.lon === currentPlace.lon &&
          curOrig.subtitle === currentPlace.subtitle
        ) {
          return;
        }
        this.origin.set(currentPlace);
      }
    });

    effect(() => {
      const orig = this.origin();
      const dest = this.destination();
      const depDate = this.departureDate();
      const depTime = this.departureTime();

      this.routeSub?.unsubscribe();
      this.routeSub = null;

      if (!orig || !dest) {
        this.isRouting.set(false);
        this.routingError.set(null);
        this.routeResponse.set(null);
        this.selectedItineraryId.set(null);
        this.focusedLegId.set(null);
        this.panelView.set('planner');
        return;
      }

      this.isRouting.set(true);
      this.routingError.set(null);
      this.selectedItineraryId.set(null);
      this.focusedLegId.set(null);
      this.panelView.set('planner');

      this.routeSub = this.routing
        .queryRoutes({
          origin: {
            label: orig.label,
            lat: orig.lat,
            lon: orig.lon,
            stationId: orig.stationId,
          },
          destination: {
            label: dest.label,
            lat: dest.lat,
            lon: dest.lon,
            stationId: dest.stationId,
          },
          departureTimeIso: dateTimeInputToIso(depDate, depTime, orig.lon),
        })
        .subscribe({
          next: (res) => {
            this.routeResponse.set(res);
            this.isRouting.set(false);
          },
          error: (err) => {
            console.error('Route query failed:', err);
            this.routeResponse.set(null);
            this.routingError.set(
              'Unable to retrieve routes from the routing backend.',
            );
            this.isRouting.set(false);
          },
        });
    });
  }

  ngOnInit(): void {
    if (typeof window !== 'undefined' && 'matchMedia' in window) {
      this.mobileMq = window.matchMedia('(max-width: 639px) and (min-height: 501px)');
      this.isMobilePortrait.set(this.mobileMq.matches);
      this.mobileMq.addEventListener('change', this.onMobileMqChange);
    }

    this.geo.requestCurrentLocation();
  }

  ngOnDestroy(): void {
    this.routeSub?.unsubscribe();
    this.mobileMq?.removeEventListener('change', this.onMobileMqChange);
  }

  onOriginSelected(place: SelectedPlace): void {
    this.userModifiedOrigin = true;
    this.origin.set(place);
  }

  onOriginCleared(): void {
    this.userModifiedOrigin = true;
    this.origin.set(null);
  }

  onDestinationSelected(place: SelectedPlace): void {
    this.destination.set(place);
  }

  onDestinationCleared(): void {
    this.destination.set(null);
  }

  onUseCurrentLocation(target: 'origin' | 'destination'): void {
    const g = this.geoState();
    if (g.status === 'granted' && g.lat !== undefined && g.lon !== undefined) {
      const nearest = this.locationIndex.findNearestStation(g.lat, g.lon, 50000);
      const place: SelectedPlace = {
        kind: 'current_location',
        label: 'Current Location',
        subtitle: nearest
          ? `Near ${nearest.station.name}`
          : `${g.lat.toFixed(4)}, ${g.lon.toFixed(4)}`,
        lat: g.lat,
        lon: g.lon,
      };
      if (target === 'origin') {
        this.userModifiedOrigin = false;
        this.origin.set(place);
      } else {
        this.destination.set(place);
      }
    } else {
      this.pendingGpsTarget = target;
      if (target === 'origin') this.userModifiedOrigin = false;
      this.geo.requestCurrentLocation();
    }
  }

  retryGeolocation(): void {
    this.pendingGpsTarget = 'origin';
    this.userModifiedOrigin = false;
    this.geo.requestCurrentLocation();
  }

  swapEndpoints(): void {
    this.userModifiedOrigin = true;
    const prevOrig = this.origin();
    const prevDest = this.destination();
    this.origin.set(prevDest);
    this.destination.set(prevOrig);
  }

  onDepartureDateChange(event: Event): void {
    const val = (event.target as HTMLInputElement).value;
    if (val) {
      this.departureDate.set(val);
    }
  }

  onDepartureTimeChange(event: Event): void {
    const val = (event.target as HTMLInputElement).value;
    if (val) {
      this.departureTime.set(val);
    }
  }

  shiftDepartureMinutes(deltaMinutes: number): void {
    const [hStr, mStr] = this.departureTime().split(':');
    const h = Number(hStr);
    const m = Number(mStr);
    if (Number.isNaN(h) || Number.isNaN(m)) {
      this.resetDepartureNow();
      return;
    }
    const rawTotal = h * 60 + m + deltaMinutes;
    const dayShift = Math.floor(rawTotal / 1440);
    const total = ((rawTotal % 1440) + 1440) % 1440;
    const nh = String(Math.floor(total / 60)).padStart(2, '0');
    const nm = String(total % 60).padStart(2, '0');
    this.departureTime.set(`${nh}:${nm}`);
    if (dayShift !== 0) {
      const dm = /^(\d{4})-(\d{2})-(\d{2})$/.exec(this.departureDate());
      if (dm) {
        const dt = new Date(Number(dm[1]), Number(dm[2]) - 1, Number(dm[3]) + dayShift);
        const y = String(dt.getFullYear());
        const mo = String(dt.getMonth() + 1).padStart(2, '0');
        const da = String(dt.getDate()).padStart(2, '0');
        this.departureDate.set(`${y}-${mo}-${da}`);
      }
    }
  }

  resetDepartureNow(): void {
    this.departureDate.set(currentLocalDateInput());
    this.departureTime.set(currentLocalTimeInput());
  }

  applyPresetRoute(originQuery: string, destQuery: string): void {
    const origHit = this.locationIndex.search(originQuery, undefined, 1)[0];
    const destHit = this.locationIndex.search(destQuery, undefined, 1)[0];
    if (!origHit || !destHit) return;
    this.userModifiedOrigin = true;
    this.origin.set({
      kind: 'station',
      label: origHit.station.name,
      subtitle: origHit.station.modes.join(' · ') || 'Transit stop',
      lat: origHit.station.lat,
      lon: origHit.station.lon,
      stationId: origHit.station.id,
      didok: origHit.station.didok,
      modes: origHit.station.modes,
    });
    this.destination.set({
      kind: 'station',
      label: destHit.station.name,
      subtitle: destHit.station.modes.join(' · ') || 'Transit stop',
      lat: destHit.station.lat,
      lon: destHit.station.lon,
      stationId: destHit.station.id,
      didok: destHit.station.didok,
      modes: destHit.station.modes,
    });
  }

  selectItinerary(itinerary: Itinerary): void {
    this.selectedItineraryId.set(itinerary.id);
    this.focusedLegId.set(null);
    this.panelView.set('details');
    this.panelCollapsed.set(false);
  }

  returnToPlanner(): void {
    this.panelView.set('planner');
    this.focusedLegId.set(null);
  }

  collapsePanel(): void {
    this.panelCollapsed.set(true);
    this.sheetTall.set(false);
  }

  expandPanel(): void {
    this.panelCollapsed.set(false);
  }

  toggleSheetHeight(): void {
    this.sheetTall.update((v) => !v);
  }

  onLegFocused(legId: string | null): void {
    this.focusedLegId.set(legId);

    if (legId !== null && this.isMobilePortrait() && this.sheetTall()) {
      this.sheetTall.set(false);
    }
  }

  buildPearlNodes(trip: Itinerary): PearlNodeSpec[] {
    const transitLegs = trip.legs.filter((l) => l.mode !== 'walk');
    const firstLeg = trip.legs[0];
    const lastLeg = trip.legs[trip.legs.length - 1];
    const nodes: PearlNodeSpec[] = [
      {
        key: `${trip.id}-start`,
        type: 'start',
        walk: firstLeg?.mode === 'walk' ? 'departure' : null,
        arrival: null,
        departure: trip.departureTimeIso,
      },
    ];

    for (let i = 0; i < trip.transfers.length; i++) {
      const legBefore = transitLegs[i];
      const legAfter = transitLegs[i + 1];
      nodes.push({
        key: `${trip.id}-xfer-${i}`,
        type: 'stop',
        walk: null,
        arrival: legBefore?.to.timeIso ?? null,
        departure: legAfter?.from.timeIso ?? null,
      });
    }

    nodes.push({
      key: `${trip.id}-end`,
      type: 'end',
      walk: lastLeg?.mode === 'walk' ? 'arrival' : null,
      arrival: trip.arrivalTimeIso,
      departure: null,
    });

    return nodes;
  }

  modeIcon(mode: LegMode): string {
    switch (mode) {
      case 'walk':
        return 'walk-small';
      case 'shared_bike':
        return 'bicycle-small';
      case 'tram':
        return 'tram-small';
      case 'bus':
        return 'bus-small';
      case 'ferry':
        return 'ship-steering-wheel-small';
      case 'cable_car':
      case 'funicular':
        return 'cable-car-profile-small';
      default:
        return 'train-small';
    }
  }

  formatTime(iso: string): string {
    const match = /^\d{4}-\d{2}-\d{2}T(\d{2}:\d{2}):\d{2}[+-]\d{2}:\d{2}$/.exec(iso);
    if (match) {
      return match[1];
    }
    return new Date(iso).toLocaleTimeString([], {
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    });
  }

  formatDuration(sec: number): string {
    const mins = Math.max(1, Math.round(sec / 60));
    if (mins < 60) return `${mins} min`;
    const h = Math.floor(mins / 60);
    const m = mins % 60;
    return m ? `${h}h ${m}m` : `${h}h`;
  }

  formatWalkMins(sec: number): number {
    return Math.max(1, Math.round(sec / 60));
  }

  formatDistance(meters: number): string {
    if (meters < 1000) return `${meters} m`;
    return `${(meters / 1000).toFixed(1)} km`;
  }

  tripMetaSummary(trip: Itinerary): string {
    const parts: string[] = [];
    const xferLabel =
      trip.transfersCount === 0
        ? 'Direct'
        : trip.transfersCount === 1
          ? '1 transfer'
          : `${trip.transfersCount} transfers`;
    if (trip.tag && trip.tag.toLowerCase() !== xferLabel.toLowerCase()) {
      parts.push(trip.tag);
    }
    parts.push(xferLabel);
    if (trip.totalWalkM > 0) {
      parts.push(`${this.formatDistance(trip.totalWalkM)} walk`);
    }
    return parts.join(' · ');
  }

  tripZonesChip(trip: Itinerary): string {
    const zones = trip.ticketing?.zones ?? [];
    if (zones.length === 0) return '';
    if (zones[0] === 'Direct Traffic') {
      return 'Direct Traffic';
    }
    if (zones.every((z) => z.startsWith('Zone '))) {
      const letters = zones.map((z) => z.slice(5));
      return letters.length === 1 ? `Zone ${letters[0]}` : `Zones ${letters.join('+')}`;
    }
    const firstPrefix = zones[0].split(' ')[0];
    if (zones.every((z) => z.startsWith(`${firstPrefix} `))) {
      const nums = zones.map((z) => z.slice(firstPrefix.length + 1));
      if (nums.length <= 3) {
        return `${firstPrefix} ${nums.join('+')}`;
      }
      return `${firstPrefix} ${nums.length} zones`;
    }
    return zones.slice(0, 2).join(' + ');
  }

  formatFare(trip: Itinerary): string {
    const ticket = trip.ticketing;
    if (ticket) {
      if (ticket.regularFare <= 0) return '';
      const prefix = ticket.isEstimate ? '~' : '';
      return `${prefix}${ticket.currency} ${ticket.regularFare.toFixed(2)}`;
    }
    if (trip.fareEstimateChf <= 0) return '';
    const lon = trip.legs[0]?.from.lon ?? 8.5;
    const currency = lon < -20 ? 'CAD' : 'CHF';
    return `${currency} ${trip.fareEstimateChf.toFixed(2)}`;
  }
}
