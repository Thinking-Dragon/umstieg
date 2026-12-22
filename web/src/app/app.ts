import {
  Component,
  OnDestroy,
  OnInit,
  computed,
  effect,
  inject,
  signal,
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

function currentLocalTimeInput(): string {
  const now = new Date();
  const hh = String(now.getHours()).padStart(2, '0');
  const mm = String(now.getMinutes()).padStart(2, '0');
  return `${hh}:${mm}`;
}

function timeInputToIso(hhmm: string): string {
  const now = new Date();
  const [hStr, mStr] = hhmm.split(':');
  const h = Number(hStr);
  const m = Number(mStr);
  if (!Number.isNaN(h) && !Number.isNaN(m)) {
    now.setHours(h, m, 0, 0);
  }
  return now.toISOString();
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
  readonly departureTime = signal<string>(currentLocalTimeInput());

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

      if (
        this.pendingGpsTarget === 'origin' ||
        (!this.userModifiedOrigin &&
          (this.origin() === null || this.origin()?.kind === 'current_location'))
      ) {
        this.pendingGpsTarget = null;
        this.origin.set(currentPlace);
      }
    });

    effect(() => {
      const orig = this.origin();
      const dest = this.destination();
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
          departureTimeIso: timeInputToIso(depTime),
        })
        .subscribe({
          next: (res) => {
            this.routeResponse.set(res);
            this.isRouting.set(false);
          },
          error: (err) => {
            console.error('Route query failed:', err);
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

  onDepartureTimeChange(event: Event): void {
    const val = (event.target as HTMLInputElement).value;
    if (val) {
      this.departureTime.set(val);
    }
  }

  resetDepartureNow(): void {
    this.departureTime.set(currentLocalTimeInput());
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
}
