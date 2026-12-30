import { Component, computed, input, output, signal } from '@angular/core';
import { SbbChipLabel } from '@sbb-esta/lyne-angular/chip-label';
import { SbbIcon } from '@sbb-esta/lyne-angular/icon';
import { SbbJourneyHeader } from '@sbb-esta/lyne-angular/journey-header';
import {
  AirportWeatherSummary,
  FlightLegMeta,
  Itinerary,
  LegMode,
  TicketingInfo,
  TransferSegment,
  TripLeg,
} from '../../models/routing.model';

export interface GatePinRequest {
  departureIata: string;
  arrivalIata: string;
  departureTimeIso: string;
  arrivalTimeIso: string;
  gate: string;
  flightNumber?: string;
}

function parseIsoDateParts(iso: string): { date: string; time: string } | null {
  const m = /^(\d{4}-\d{2}-\d{2})T(\d{2}:\d{2})/.exec(iso);
  if (!m) return null;
  return { date: m[1], time: m[2] };
}

function formatCalendarDate(ymd: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(ymd);
  if (!m) return ymd;
  const dt = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
  if (Number.isNaN(dt.getTime())) return ymd;
  const now = new Date();
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const diffDays = Math.round((dt.getTime() - today.getTime()) / 86400000);
  const formatted = dt.toLocaleDateString(undefined, {
    weekday: 'short',
    month: 'short',
    day: 'numeric',
  });
  if (diffDays === 0) return `Today · ${formatted}`;
  if (diffDays === 1) return `Tomorrow · ${formatted}`;
  return formatted;
}

function formatShortMonthDay(ymd: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(ymd);
  if (!m) return ymd;
  const dt = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
  if (Number.isNaN(dt.getTime())) return ymd;
  return dt.toLocaleDateString(undefined, {
    month: 'short',
    day: 'numeric',
  });
}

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
  readonly gatePinned = output<GatePinRequest>();

  readonly expandedLegs = signal<Record<string, boolean>>({});
  readonly gateDrafts = signal<Record<string, string>>({});

  readonly originLabel = computed(() => {
    const legs = this.itinerary().legs;
    return legs[0]?.from.name ?? 'Origin';
  });

  readonly destinationLabel = computed(() => {
    const legs = this.itinerary().legs;
    return legs[legs.length - 1]?.to.name ?? 'Destination';
  });

  readonly travelDateLabel = computed(() => {
    const it = this.itinerary();
    const isoDate = parseIsoDateParts(it.departureTimeIso)?.date;
    if (isoDate) {
      return formatCalendarDate(isoDate);
    }
    return it.ticketing?.travelDate ?? '';
  });

  readonly ticketingCards = computed<TicketingInfo[]>(() => {
    const it = this.itinerary();
    if (it.ticketingSegments && it.ticketingSegments.length > 0) {
      return it.ticketingSegments;
    }
    return it.ticketing ? [it.ticketing] : [];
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
    const ticket = it.ticketing;
    if (ticket && ticket.regularFare > 0) {
      const prefix = ticket.isEstimate ? '~' : '';
      parts.push(`${prefix}${ticket.currency} ${ticket.regularFare.toFixed(2)}`);
    } else if (it.fareEstimate > 0 && it.fareCurrency) {
      parts.push(`${it.fareCurrency} ${it.fareEstimate.toFixed(2)}`);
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

  onGateInput(legId: string, event: Event): void {
    const val = (event.target as HTMLInputElement).value;
    this.gateDrafts.update((m) => ({ ...m, [legId]: val }));
  }

  submitGatePin(leg: TripLeg, event: Event): void {
    event.preventDefault();
    event.stopPropagation();
    const meta = leg.flightMeta;
    if (!meta) return;
    const raw = (this.gateDrafts()[leg.id] ?? meta.departureGate ?? '').trim();
    if (!raw) return;
    this.gatePinned.emit({
      departureIata: meta.departureIata,
      arrivalIata: meta.arrivalIata,
      departureTimeIso: leg.from.timeIso,
      arrivalTimeIso: leg.to.timeIso,
      gate: raw,
      flightNumber: meta.flightNumber,
    });
  }

  flightGateBadge(meta: FlightLegMeta): string {
    if (meta.departureGate) {
      const prefix = meta.departureTerminal ? `T${meta.departureTerminal} · ` : '';
      const pin = meta.departureGateCoord ? ' (OSM)' : '';
      return `${prefix}Gate ${meta.departureGate}${pin}`;
    }
    if (meta.departureTerminal) {
      return `Terminal ${meta.departureTerminal} · Gate TBD`;
    }
    return 'Gate TBD · Check live board';
  }

  flightScheduleBadge(meta: FlightLegMeta): string {
    if (meta.scheduleKind === 'live_connector') return 'Live Connector';
    if (meta.scheduleKind === 'user_flight') return 'My Flight';
    return 'Estimated Corridor';
  }

  formatWeather(wx: AirportWeatherSummary | undefined): string {
    if (!wx) return '';
    const parts: string[] = [];
    if (wx.tempC !== undefined && wx.tempC !== null) {
      parts.push(`${Math.round(wx.tempC)}°C`);
    }
    if (wx.weatherText) {
      parts.push(wx.weatherText);
    }
    if (wx.flightCategory) {
      parts.push(wx.flightCategory);
    }
    if (wx.windKt !== undefined && wx.windKt !== null) {
      parts.push(`${wx.windKt}kt`);
    }
    return parts.join(' · ');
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

  formatTicketPrice(ticket: TicketingInfo): string {
    if (ticket.regularFare <= 0) {
      return ticket.authority.startsWith('Air Corridor') ? 'Airline fare' : 'Free';
    }
    const prefix = ticket.isEstimate ? '~' : '';
    return `${prefix}${ticket.currency} ${ticket.regularFare.toFixed(2)}`;
  }

  formatReducedPrice(ticket: TicketingInfo): string {
    if (ticket.reducedFare === undefined || ticket.reducedFare === null) {
      return '';
    }
    const label = ticket.reducedLabel || 'Reduced';
    const prefix = ticket.isEstimate ? '~' : '';
    return `${label}: ${prefix}${ticket.currency} ${ticket.reducedFare.toFixed(2)}`;
  }

  formatValidityWindow(ticket: TicketingInfo): string {
    const start = parseIsoDateParts(ticket.validFromIso);
    const end = parseIsoDateParts(ticket.validUntilIso);
    if (!start || !end) {
      return ticket.validityLabel;
    }
    if (start.date === end.date) {
      return `${formatShortMonthDay(start.date)}, ${start.time} → ${end.time}`;
    }
    return `${formatShortMonthDay(start.date)}, ${start.time} → ${formatShortMonthDay(end.date)}, ${end.time}`;
  }

  zonePillClass(ticket: TicketingInfo, idx: number): string {
    const tone = ticket.zoneTones?.[idx];
    switch (tone) {
      case 'blue':
      case 'sky':
        return 'zone-pill--blue';
      case 'teal':
        return 'zone-pill--teal';
      case 'amber':
        return 'zone-pill--amber';
      case 'purple':
        return 'zone-pill--purple';
      case 'red':
        return 'zone-pill--red';
      default:
        return 'zone-pill--neutral';
    }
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
