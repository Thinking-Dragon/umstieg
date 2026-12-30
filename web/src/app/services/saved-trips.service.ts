import { Injectable, computed, inject, signal } from '@angular/core';
import { HttpClient } from '@angular/common/http';
import { firstValueFrom } from 'rxjs';
import {
  CreateSavedTripRequest,
  DueNotificationItem,
  LiveTripRecheckResult,
  NotificationEndpointInfo,
  SavedTripRecord,
  UpdateSavedTripRequest,
} from '../models/account.model';
import { AuthService } from './auth.service';
import { PlatformService } from './platform.service';

const OFFLINE_TRIPS_KEY = 'umstieg_offline_trips_vault_v1';

@Injectable({ providedIn: 'root' })
export class SavedTripsService {
  private readonly http = inject(HttpClient);
  private readonly auth = inject(AuthService);
  private readonly platform = inject(PlatformService);

  readonly trips = signal<SavedTripRecord[]>([]);
  readonly loading = signal<boolean>(false);
  readonly saving = signal<boolean>(false);
  readonly error = signal<string | null>(null);
  readonly endpoints = signal<NotificationEndpointInfo[]>([]);
  readonly upcomingAlerts = signal<DueNotificationItem[]>([]);
  readonly activeBanner = signal<{
    tripId: string;
    title: string;
    message: string;
    leadMinutes: number;
  } | null>(null);
  readonly pushEnabled = signal<boolean>(false);

  readonly upcomingCount = computed<number>(
    () =>
      this.trips().filter(
        (t) => t.status !== 'archived' && t.status !== 'completed',
      ).length,
  );

  private pollTimer: ReturnType<typeof setInterval> | null = null;
  private seenNotificationIds = new Set<string>();

  async hydrateOfflineVault(): Promise<void> {
    const raw = await this.platform.getStoredValue(OFFLINE_TRIPS_KEY);
    if (!raw) {
      return;
    }
    try {
      const parsed = JSON.parse(raw) as SavedTripRecord[];
      if (Array.isArray(parsed) && parsed.length > 0 && this.trips().length === 0) {
        this.trips.set(parsed);
      }
    } catch {
      void 0;
    }
  }

  private async persistOfflineVault(items: SavedTripRecord[]): Promise<void> {
    try {
      await this.platform.setStoredValue(OFFLINE_TRIPS_KEY, JSON.stringify(items));
    } catch {
      void 0;
    }
  }

  async loadTrips(): Promise<SavedTripRecord[]> {
    if (!this.auth.isAuthenticated()) {
      this.trips.set([]);
      return [];
    }
    this.loading.set(true);
    this.error.set(null);
    try {
      const items = await firstValueFrom(
        this.http.get<SavedTripRecord[]>(this.platform.apiUrl('/api/v1/trips'), {
          headers: this.auth.authHeaders(),
          withCredentials: !this.platform.isNativeApp(),
        }),
      );
      this.trips.set(items);
      await this.persistOfflineVault(items);
      for (const trip of items) {
        if (trip.status !== 'archived' && trip.status !== 'completed') {
          await this.platform.scheduleLocalTripAlerts(trip);
        }
      }
      this.startNotificationPolling();
      return items;
    } catch {
      await this.hydrateOfflineVault();
      if (this.trips().length === 0) {
        this.error.set('Could not load saved trips.');
      }
      return this.trips();
    } finally {
      this.loading.set(false);
    }
  }

  async saveTrip(req: CreateSavedTripRequest): Promise<SavedTripRecord | null> {
    this.saving.set(true);
    this.error.set(null);
    try {
      const created = await firstValueFrom(
        this.http.post<SavedTripRecord>(this.platform.apiUrl('/api/v1/trips'), req, {
          headers: this.auth.authHeaders(),
          withCredentials: !this.platform.isNativeApp(),
        }),
      );
      const next = [created, ...this.trips().filter((t) => t.id !== created.id)].sort(
        (a, b) => Date.parse(a.plannedDepartureIso) - Date.parse(b.plannedDepartureIso),
      );
      this.trips.set(next);
      await this.persistOfflineVault(next);
      await this.platform.scheduleLocalTripAlerts(created);
      await this.platform.triggerHaptic('light');
      return created;
    } catch (err) {
      const msg = (err as { error?: { error?: string } })?.error?.error;
      this.error.set(msg || 'Could not save trip.');
      return null;
    } finally {
      this.saving.set(false);
    }
  }

  async updateTrip(
    id: string,
    req: UpdateSavedTripRequest,
  ): Promise<SavedTripRecord | null> {
    this.error.set(null);
    try {
      const updated = await firstValueFrom(
        this.http.patch<SavedTripRecord>(
          this.platform.apiUrl(`/api/v1/trips/${id}`),
          req,
          {
            headers: this.auth.authHeaders(),
            withCredentials: !this.platform.isNativeApp(),
          },
        ),
      );
      const next = this.trips().map((t) => (t.id === id ? updated : t));
      this.trips.set(next);
      await this.persistOfflineVault(next);
      await this.platform.cancelLocalTripAlerts(id);
      if (updated.status === 'upcoming' || updated.status === 'scheduled') {
        await this.platform.scheduleLocalTripAlerts(updated);
      }
      return updated;
    } catch {
      this.error.set('Could not update saved trip.');
      return null;
    }
  }

  async deleteTrip(id: string): Promise<boolean> {
    this.error.set(null);
    try {
      await firstValueFrom(
        this.http.delete(this.platform.apiUrl(`/api/v1/trips/${id}`), {
          headers: this.auth.authHeaders(),
          withCredentials: !this.platform.isNativeApp(),
        }),
      );
      const next = this.trips().filter((t) => t.id !== id);
      this.trips.set(next);
      await this.persistOfflineVault(next);
      await this.platform.cancelLocalTripAlerts(id);
      return true;
    } catch {
      this.error.set('Could not delete saved trip.');
      return false;
    }
  }

  async recheckTrip(id: string): Promise<LiveTripRecheckResult | null> {
    try {
      const result = await firstValueFrom(
        this.http.post<LiveTripRecheckResult>(
          this.platform.apiUrl(`/api/v1/trips/${id}/recheck`),
          {},
          {
            headers: this.auth.authHeaders(),
            withCredentials: !this.platform.isNativeApp(),
          },
        ),
      );
      const next = this.trips().map((t) =>
        t.id === id ? { ...t, liveStatusCache: result } : t,
      );
      this.trips.set(next);
      await this.persistOfflineVault(next);
      return result;
    } catch {
      return null;
    }
  }

  async loadNotificationEndpoints(): Promise<void> {
    if (!this.auth.isAuthenticated()) {
      this.endpoints.set([]);
      return;
    }
    try {
      const list = await firstValueFrom(
        this.http.get<NotificationEndpointInfo[]>(
          this.platform.apiUrl('/api/v1/notifications/endpoints'),
          {
            headers: this.auth.authHeaders(),
            withCredentials: !this.platform.isNativeApp(),
          },
        ),
      );
      this.endpoints.set(list);
      this.pushEnabled.set(list.some((e) => e.enabled));
    } catch {
      void 0;
    }
  }

  async enableNotifications(): Promise<boolean> {
    if (!this.auth.isAuthenticated()) {
      return false;
    }
    const perm = await this.platform.requestNotificationPermission();
    let endpointToken = `browser-tab:${this.platform.clientKind()}:${Date.now()}`;
    let webPushKeys: Record<string, unknown> | undefined;
    const channel = this.platform.isNativeApp() ? 'fcm' : 'web_push';

    if (!this.platform.isNativeApp() && 'serviceWorker' in navigator) {
      try {
        const reg = await navigator.serviceWorker.register('/umstieg-sw.js');
        const vapidKey = this.auth.authConfig().webPushPublicKey;
        if (perm === 'granted' && vapidKey && reg.pushManager) {
          const existing = await reg.pushManager.getSubscription();
          const sub =
            existing ??
            (await reg.pushManager.subscribe({
              userVisibleOnly: true,
              applicationServerKey: this.urlBase64ToUint8Array(vapidKey),
            }));
          const json = sub.toJSON();
          if (json.endpoint) {
            endpointToken = json.endpoint;
            webPushKeys = (json.keys as Record<string, unknown>) ?? undefined;
          }
        }
      } catch {
        void 0;
      }
    }

    try {
      const saved = await firstValueFrom(
        this.http.post<NotificationEndpointInfo>(
          this.platform.apiUrl('/api/v1/notifications/endpoints'),
          {
            channel,
            endpointToken,
            webPushKeys,
            deviceLabel: this.platform.deviceLabel(),
          },
          {
            headers: this.auth.authHeaders(),
            withCredentials: !this.platform.isNativeApp(),
          },
        ),
      );
      this.endpoints.set([
        saved,
        ...this.endpoints().filter((e) => e.id !== saved.id),
      ]);
      this.pushEnabled.set(true);
      this.startNotificationPolling();
      return true;
    } catch {
      return false;
    }
  }

  async removeEndpoint(id: string): Promise<void> {
    try {
      await firstValueFrom(
        this.http.delete(
          this.platform.apiUrl(`/api/v1/notifications/endpoints/${id}`),
          {
            headers: this.auth.authHeaders(),
            withCredentials: !this.platform.isNativeApp(),
          },
        ),
      );
      const next = this.endpoints().filter((e) => e.id !== id);
      this.endpoints.set(next);
      this.pushEnabled.set(next.some((e) => e.enabled));
    } catch {
      void 0;
    }
  }

  dismissBanner(): void {
    this.activeBanner.set(null);
  }

  stopNotificationPolling(): void {
    if (this.pollTimer) {
      clearInterval(this.pollTimer);
      this.pollTimer = null;
    }
  }

  private startNotificationPolling(): void {
    if (this.pollTimer) {
      return;
    }
    void this.checkUpcomingAlerts();
    this.pollTimer = setInterval(() => {
      if (this.auth.isAuthenticated()) {
        void this.checkUpcomingAlerts();
      } else {
        this.stopNotificationPolling();
      }
    }, 45_000);
  }

  private async checkUpcomingAlerts(): Promise<void> {
    try {
      const items = await firstValueFrom(
        this.http.get<DueNotificationItem[]>(
          this.platform.apiUrl('/api/v1/notifications/upcoming'),
          {
            headers: this.auth.authHeaders(),
            withCredentials: !this.platform.isNativeApp(),
          },
        ),
      );
      this.upcomingAlerts.set(items);
      const now = Date.now();
      for (const item of items) {
        if (this.seenNotificationIds.has(item.id)) {
          continue;
        }
        const fireMs = Date.parse(item.fireAtIso);
        const isDue = item.status === 'sent' || (Number.isFinite(fireMs) && fireMs <= now + 60_000);
        if (isDue) {
          this.seenNotificationIds.add(item.id);
          const trip = this.trips().find((t) => t.id === item.savedTripId);
          const title =
            (item.payload?.['title'] as string) || trip?.title || 'Upcoming saved trip';
          const body =
            (item.payload?.['body'] as string) ||
            `Time to prepare for ${title}. Tap to check live status & launch Go.`;
          this.activeBanner.set({
            tripId: item.savedTripId,
            title,
            message: body,
            leadMinutes: item.leadMinutes,
          });
          await this.platform.showImmediateNotification(
            `Umstieg · ${title}`,
            body,
            `/go/${item.savedTripId}`,
          );
          break;
        }
      }
    } catch {
      void 0;
    }
  }

  private urlBase64ToUint8Array(base64String: string): Uint8Array<ArrayBuffer> {
    const padding = '='.repeat((4 - (base64String.length % 4)) % 4);
    const base64 = (base64String + padding).replace(/-/g, '+').replace(/_/g, '/');
    const rawData = window.atob(base64);
    const buffer = new ArrayBuffer(rawData.length);
    const output = new Uint8Array(buffer);
    for (let i = 0; i < rawData.length; i += 1) {
      output[i] = rawData.charCodeAt(i);
    }
    return output;
  }
}
