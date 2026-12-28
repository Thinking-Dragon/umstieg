import { Component, computed, input, output, signal } from '@angular/core';
import { SbbChipLabel } from '@sbb-esta/lyne-angular/chip-label';
import { SbbIcon } from '@sbb-esta/lyne-angular/icon';
import { SbbJourneyHeader } from '@sbb-esta/lyne-angular/journey-header';
import {
  Itinerary,
  LegMode,
  TransferSegment,
  TripLeg,
} from '../../models/routing.model';

@Component({
  selector: 'app-trip-summary-panel',
  standalone: true,
  imports: [SbbJourneyHeader, SbbChipLabel, SbbIcon],
  templateUrl: './trip-summary-panel.html',
  styleUrl: './trip-summary-panel.css',
})
export class TripSummaryPanelComponent {
  readonly itinerary = input.required<Itinerary>();
  readonly focusedLegId = input<string | null>(null);

  readonly legSelected = output<string | null>();

  readonly expandedLegs = signal<Record<string, boolean>>({});

  readonly originLabel = computed(() => {
    const legs = this.itinerary().legs;
    return legs[0]?.from.name ?? 'Origin';
  });

  readonly destinationLabel = computed(() => {
    const legs = this.itinerary().legs;
    return legs[legs.length - 1]?.to.name ?? 'Destination';
  });

  readonly summaryFacts = computed(() => {
    const it = this.itinerary();
    const parts: string[] = [];
    parts.push(
      it.transfersCount === 0
        ? 'Direct'
        : it.transfersCount === 1
          ? '1 transfer'
          : `${it.transfersCount} transfers`,
    );
    if (it.totalWalkM > 0) {
      parts.push(`${this.formatDistance(it.totalWalkM)} walk`);
    }
    if (it.fareEstimateChf > 0) {
      const lon = it.legs[0]?.from.lon ?? 8.5;
      const currency = lon < -20 ? 'CAD' : 'CHF';
      parts.push(`${currency} ${it.fareEstimateChf.toFixed(2)}`);
    }
    return parts.join(' · ');
  });

  getTransferAfter(legId: string): TransferSegment | undefined {
    return this.itinerary().transfers.find((t) => t.afterLegId === legId);
  }

  onLegClick(legId: string): void {
    const next = this.focusedLegId() === legId ? null : legId;
    this.legSelected.emit(next);
  }

  clearFocus(): void {
    this.legSelected.emit(null);
  }

  toggleStops(legId: string, event: MouseEvent): void {
    event.stopPropagation();
    const cur = this.expandedLegs();
    this.expandedLegs.set({ ...cur, [legId]: !cur[legId] });
  }

  formatLegMeta(leg: TripLeg): string {
    const parts = [
      this.formatDuration(leg.durationSec),
      this.formatDistance(leg.distanceM),
    ];
    if (leg.operator) {
      parts.push(leg.operator);
    }
    return parts.join(' · ');
  }

  formatTransferMeta(xfer: TransferSegment): string {
    const parts = [this.formatDuration(xfer.durationSec)];
    if (xfer.walkDistanceM > 0) {
      parts.push(`${this.formatDistance(xfer.walkDistanceM)} walk`);
    }
    if (xfer.fromPlatform && xfer.toPlatform) {
      parts.push(`${xfer.fromPlatform} → ${xfer.toPlatform}`);
    }
    return parts.join(' · ');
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

  formatDistance(meters: number): string {
    if (meters < 1000) return `${meters} m`;
    return `${(meters / 1000).toFixed(1)} km`;
  }
}
