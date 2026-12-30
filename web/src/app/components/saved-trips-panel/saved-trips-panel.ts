import { Component, computed, inject, input, output, signal } from '@angular/core';
import { CommonModule } from '@angular/common';
import { SbbIcon } from '@sbb-esta/lyne-angular/icon';
import { SbbLoadingIndicator } from '@sbb-esta/lyne-angular/loading-indicator';
import {
  LiveTripRecheckResult,
  SavedTripRecord,
} from '../../models/account.model';
import { AuthService } from '../../services/auth.service';
import { SavedTripsService } from '../../services/saved-trips.service';

const ALERT_PRESETS: { label: string; minutes: number }[] = [
  { label: '24h before', minutes: 1440 },
  { label: '3h before', minutes: 180 },
  { label: '90m before', minutes: 90 },
  { label: '30m before', minutes: 30 },
  { label: '15m before', minutes: 15 },
];

@Component({
  selector: 'app-saved-trips-panel',
  standalone: true,
  imports: [CommonModule, SbbIcon, SbbLoadingIndicator],
  templateUrl: './saved-trips-panel.html',
  styleUrl: './saved-trips-panel.css',
})
export class SavedTripsPanelComponent {
  readonly auth = inject(AuthService);
  readonly savedTrips = inject(SavedTripsService);

  readonly readyTripId = input<string | null>(null);

  readonly openTripDetails = output<SavedTripRecord>();
  readonly startTripGo = output<SavedTripRecord>();
  readonly switchToFlightBuilder = output<void>();
  readonly switchToExplore = output<void>();
  readonly dismissReadySheet = output<void>();

  readonly alertPresets = ALERT_PRESETS;
  readonly editingTripId = signal<string | null>(null);
  readonly editTitle = signal<string>('');
  readonly editNotes = signal<string>('');
  readonly editAlerts = signal<number[]>([1440, 90, 30]);
  readonly editGate = signal<string>('');
  readonly recheckingId = signal<string | null>(null);
  readonly recheckResult = signal<Record<string, LiveTripRecheckResult>>({});

  readonly readyTrip = computed<SavedTripRecord | null>(() => {
    const id = this.readyTripId();
    if (!id) {
      return null;
    }
    return this.savedTrips.trips().find((t) => t.id === id) ?? null;
  });

  startEditing(trip: SavedTripRecord, ev: Event): void {
    ev.stopPropagation();
    if (this.editingTripId() === trip.id) {
      this.editingTripId.set(null);
      return;
    }
    this.editingTripId.set(trip.id);
    this.editTitle.set(trip.title);
    this.editNotes.set(trip.notes || '');
    this.editAlerts.set([...(trip.alertLeadMinutes || [90, 30])]);
    this.editGate.set(trip.flights?.[0]?.gate || '');
  }

  toggleEditAlert(mins: number): void {
    const cur = this.editAlerts();
    if (cur.includes(mins)) {
      this.editAlerts.set(cur.filter((v) => v !== mins));
    } else {
      this.editAlerts.set([...cur, mins].sort((a, b) => b - a));
    }
  }

  onEditTitle(ev: Event): void {
    this.editTitle.set((ev.target as HTMLInputElement).value);
  }

  onEditNotes(ev: Event): void {
    this.editNotes.set((ev.target as HTMLTextAreaElement).value);
  }

  onEditGate(ev: Event): void {
    this.editGate.set((ev.target as HTMLInputElement).value);
  }

  async saveEdit(trip: SavedTripRecord): Promise<void> {
    const updatedFlights = trip.flights?.length
      ? trip.flights.map((f, idx) =>
          idx === 0 ? { ...f, gate: this.editGate().trim() } : f,
        )
      : undefined;
    await this.savedTrips.updateTrip(trip.id, {
      title: this.editTitle().trim() || trip.title,
      notes: this.editNotes().trim(),
      alertLeadMinutes: this.editAlerts(),
      flights: updatedFlights,
    });
    this.editingTripId.set(null);
  }

  async deleteTrip(trip: SavedTripRecord, ev: Event): Promise<void> {
    ev.stopPropagation();
    await this.savedTrips.deleteTrip(trip.id);
    if (this.editingTripId() === trip.id) {
      this.editingTripId.set(null);
    }
  }

  async recheckTrip(trip: SavedTripRecord, ev?: Event): Promise<void> {
    ev?.stopPropagation();
    this.recheckingId.set(trip.id);
    const res = await this.savedTrips.recheckTrip(trip.id);
    if (res) {
      this.recheckResult.update((m) => ({ ...m, [trip.id]: res }));
    }
    this.recheckingId.set(null);
  }

  liveStatusFor(trip: SavedTripRecord): LiveTripRecheckResult | null {
    return this.recheckResult()[trip.id] ?? trip.liveStatusCache ?? null;
  }

  countdownBadge(trip: SavedTripRecord): { text: string; urgent: boolean } {
    const depMs = Date.parse(trip.plannedDepartureIso);
    if (!Number.isFinite(depMs)) {
      return { text: 'SCHEDULED', urgent: false };
    }
    const diffMin = Math.round((depMs - Date.now()) / 60_000);
    if (diffMin <= 0 && diffMin > -180) {
      return { text: 'IN PROGRESS', urgent: true };
    }
    if (diffMin <= -180) {
      return { text: 'PAST TRIP', urgent: false };
    }
    if (diffMin <= 90) {
      return { text: `LEAVES IN ${diffMin}M`, urgent: true };
    }
    if (diffMin < 24 * 60) {
      const h = Math.floor(diffMin / 60);
      const m = diffMin % 60;
      return { text: `TODAY · IN ${h}H ${m}M`, urgent: diffMin <= 180 };
    }
    const days = Math.floor(diffMin / (24 * 60));
    const remH = Math.floor((diffMin % (24 * 60)) / 60);
    if (days === 1) {
      return { text: `TOMORROW · IN ${24 + remH}H`, urgent: false };
    }
    const d = new Date(depMs);
    return {
      text: d.toLocaleDateString(undefined, { month: 'short', day: 'numeric' }).toUpperCase(),
      urgent: false,
    };
  }

  formatTime(iso: string): string {
    const m = iso.match(/T(\d{2}:\d{2})/);
    return m ? m[1] : iso.slice(11, 16);
  }

  formatDuration(sec: number): string {
    const mins = Math.max(1, Math.round(sec / 60));
    const h = Math.floor(mins / 60);
    const m = mins % 60;
    return h > 0 ? `${h}h ${m}m` : `${m}m`;
  }

  formatLeadChip(mins: number): string {
    if (mins >= 1440) return `${Math.round(mins / 1440)}d`;
    if (mins >= 60 && mins % 60 === 0) return `${mins / 60}h`;
    return `${mins}m`;
  }

  modeIcon(mode: string): string {
    if (mode === 'flight') return 'airplane-small';
    if (mode === 'walk') return 'walk-small';
    if (mode === 'bus') return 'bus-small';
    if (mode === 'tram') return 'tram-small';
    if (mode === 'airport_process') return 'clock-small';
    return 'train-small';
  }
}
