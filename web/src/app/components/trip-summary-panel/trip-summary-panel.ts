import { Component, computed, input, output, signal } from '@angular/core';
import { SbbTransparentButton } from '@sbb-esta/lyne-angular/button';
import { SbbChipLabel } from '@sbb-esta/lyne-angular/chip-label';
import { SbbDivider } from '@sbb-esta/lyne-angular/divider';
import { SbbIcon } from '@sbb-esta/lyne-angular/icon';
import { SbbJourneyHeader } from '@sbb-esta/lyne-angular/journey-header';
import { Itinerary, LegMode, TransferSegment } from '../../models/routing.model';

@Component({
  selector: 'app-trip-summary-panel',
  standalone: true,
  imports: [
    SbbJourneyHeader,
    SbbTransparentButton,
    SbbChipLabel,
    SbbDivider,
    SbbIcon,
  ],
  templateUrl: './trip-summary-panel.html',
  styleUrl: './trip-summary-panel.css',
})
export class TripSummaryPanelComponent {
  readonly itinerary = input.required<Itinerary>();
  readonly focusedLegId = input<string | null>(null);

  readonly back = output<void>();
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

  getTransferAfter(legId: string): TransferSegment | undefined {
    return this.itinerary().transfers.find((t) => t.afterLegId === legId);
  }

  onLegClick(legId: string): void {
    const next = this.focusedLegId() === legId ? null : legId;
    this.legSelected.emit(next);
  }

  toggleStops(legId: string, event: MouseEvent): void {
    event.stopPropagation();
    const cur = this.expandedLegs();
    this.expandedLegs.set({ ...cur, [legId]: !cur[legId] });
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

  formatDistance(meters: number): string {
    if (meters < 1000) return `${meters} m`;
    return `${(meters / 1000).toFixed(1)} km`;
  }
}
