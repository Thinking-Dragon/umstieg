import { Component, computed, input, output, signal } from '@angular/core';
import { SbbMiniButton } from '@sbb-esta/lyne-angular/button';
import { SbbChipLabel } from '@sbb-esta/lyne-angular/chip-label';
import { SbbIcon } from '@sbb-esta/lyne-angular/icon';
import { GeolocationState } from '../../models/location.model';
import { GoSnapshot, GoStopStatus } from '../../models/go-navigation.model';
import { Itinerary, LegMode, TripLeg } from '../../models/routing.model';

@Component({
  selector: 'app-go-navigation-panel',
  standalone: true,
  imports: [SbbChipLabel, SbbIcon, SbbMiniButton],
  templateUrl: './go-navigation-panel.html',
  styleUrl: './go-navigation-panel.css',
})
export class GoNavigationPanelComponent {
  readonly itinerary = input.required<Itinerary>();
  readonly snapshot = input.required<GoSnapshot>();
  readonly geoState = input<GeolocationState>({ status: 'idle' });
  readonly followUser = input<boolean>(true);
  readonly audioEnabled = input<boolean>(false);
  readonly isMobilePortrait = input<boolean>(false);

  readonly endGo = output<void>();
  readonly collapsePanel = output<void>();
  readonly toggleFollow = output<void>();
  readonly toggleAudio = output<void>();
  readonly retryGps = output<void>();
  readonly rerouteFromPosition = output<void>();
  readonly startSimulation = output<void>();
  readonly toggleSimPlay = output<void>();
  readonly scrubSimulation = output<number>();
  readonly exitSimulation = output<void>();
  readonly focusLeg = output<string>();

  readonly showAllActiveStops = signal<boolean>(false);

  readonly phaseBadgeLabel = computed(() => {
    const s = this.snapshot();
    if (s.urgency === 'alert') return 'ALIGHT SOON';
    switch (s.phase) {
      case 'locating':
        return 'LOCATING';
      case 'approaching_start':
        return s.farFromRoute ? 'PREVIEW' : 'TO START';
      case 'walking':
        return s.activeLeg?.mode === 'shared_bike' ? 'CYCLING' : 'WALKING';
      case 'boarding':
        return 'BOARD';
      case 'riding':
        return 'ON BOARD';
      case 'transfer':
        return 'TRANSFER';
      case 'arrived':
        return 'ARRIVED';
    }
  });

  readonly visibleActiveStops = computed<GoStopStatus[]>(() => {
    const stops = this.snapshot().activeStops;
    if (stops.length <= 5 || this.showAllActiveStops()) {
      return stops;
    }
    const nextIdx = stops.findIndex((s) => s.state === 'next');
    const pivot = nextIdx >= 0 ? nextIdx : 0;
    const start = Math.max(0, pivot - 1);
    const slice = stops.slice(start, start + 4);
    const last = stops[stops.length - 1];
    if (last && slice[slice.length - 1] !== last) {
      slice.push(last);
    }
    return slice;
  });

  readonly hiddenActiveStopsCount = computed(() => {
    const total = this.snapshot().activeStops.length;
    const shown = this.visibleActiveStops().length;
    return Math.max(0, total - shown);
  });

  readonly gpsStatusLabel = computed(() => {
    const s = this.snapshot();
    if (s.simulated) return 'Simulated GPS';
    const g = this.geoState();
    if (g.status === 'granted') {
      return g.accuracyM ? `GPS ±${g.accuracyM} m` : 'GPS active';
    }
    if (g.status === 'requesting') return 'Acquiring GPS…';
    if (g.status === 'denied') return 'GPS denied';
    return 'GPS unavailable';
  });

  onScrubInput(event: Event): void {
    const val = Number((event.target as HTMLInputElement).value);
    if (!Number.isNaN(val)) {
      this.scrubSimulation.emit(val / 1000);
    }
  }

  toggleActiveStops(): void {
    this.showAllActiveStops.update((v) => !v);
  }

  legWeight(leg: TripLeg): number {
    return Math.max(120, leg.durationSec);
  }

  formatTime(iso: string): string {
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

  formatDuration(sec: number): string {
    if (sec <= 0) return '0 min';
    const mins = Math.max(1, Math.round(sec / 60));
    if (mins < 60) return `${mins} min`;
    const h = Math.floor(mins / 60);
    const m = mins % 60;
    return m ? `${h}h ${m}m` : `${h}h`;
  }

  formatDistance(meters: number | null): string {
    if (meters === null) return '';
    if (meters < 50) return `${Math.max(5, Math.round(meters / 5) * 5)} m`;
    if (meters < 1000) return `${Math.round(meters / 10) * 10} m`;
    return `${(meters / 1000).toFixed(1)} km`;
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
      case 'flight':
        return 'airplane-small';
      case 'airport_process':
        return 'suitcase-small';
      default:
        return 'train-small';
    }
  }
}
