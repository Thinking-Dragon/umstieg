import { Injectable, signal } from '@angular/core';
import { SavedTripRecord } from '../models/account.model';

interface CapacitorGlobal {
  isNativePlatform?: () => boolean;
  getPlatform?: () => string;
  Plugins?: Record<string, Record<string, (...args: unknown[]) => Promise<unknown>>>;
}

const SERVER_URL_STORAGE_KEY = 'umstieg_server_url_v1';
const DEFAULT_NATIVE_SERVER_URL = 'https://maps.thinking-cloud.net';

@Injectable({ providedIn: 'root' })
export class PlatformService {
  private readonly cap: CapacitorGlobal | undefined =
    typeof window !== 'undefined'
      ? (window as unknown as { Capacitor?: CapacitorGlobal }).Capacitor
      : undefined;

  readonly isNativeApp = signal<boolean>(this.detectNativePlatform());
  readonly platformName = signal<'web' | 'android' | 'ios'>(this.detectPlatformName());
  readonly serverUrl = signal<string>(this.loadInitialServerUrl());

  private detectNativePlatform(): boolean {
    try {
      if (this.cap?.isNativePlatform?.()) {
        return true;
      }
      if (typeof window !== 'undefined') {
        const params = new URLSearchParams(window.location.search);
        if (params.get('appMode') === 'android') {
          return true;
        }
      }
    } catch {
      return false;
    }
    return false;
  }

  private detectPlatformName(): 'web' | 'android' | 'ios' {
    try {
      const p = this.cap?.getPlatform?.();
      if (p === 'android' || p === 'ios') {
        return p;
      }
      if (typeof window !== 'undefined') {
        const params = new URLSearchParams(window.location.search);
        if (params.get('appMode') === 'android') {
          return 'android';
        }
      }
    } catch {
      return 'web';
    }
    return 'web';
  }

  private loadInitialServerUrl(): string {
    if (!this.detectNativePlatform()) {
      return '';
    }
    try {
      const saved = window.localStorage.getItem(SERVER_URL_STORAGE_KEY);
      if (saved && saved.trim()) {
        return saved.trim().replace(/\/+$/, '');
      }
    } catch {
      return DEFAULT_NATIVE_SERVER_URL;
    }
    return DEFAULT_NATIVE_SERVER_URL;
  }

  setServerUrl(rawUrl: string): void {
    const cleaned = rawUrl.trim().replace(/\/+$/, '');
    this.serverUrl.set(cleaned);
    try {
      if (cleaned) {
        window.localStorage.setItem(SERVER_URL_STORAGE_KEY, cleaned);
      } else {
        window.localStorage.removeItem(SERVER_URL_STORAGE_KEY);
      }
    } catch {
      return;
    }
  }

  apiUrl(path: string): string {
    const base = this.serverUrl();
    if (!base) {
      return path;
    }
    if (path.startsWith('http://') || path.startsWith('https://')) {
      return path;
    }
    return `${base}${path.startsWith('/') ? path : `/${path}`}`;
  }

  clientKind(): 'web' | 'android' {
    return this.isNativeApp() ? 'android' : 'web';
  }

  deviceLabel(): string {
    if (this.isNativeApp()) {
      return `Umstieg Android App (${this.platformName()})`;
    }
    if (typeof navigator !== 'undefined' && navigator.userAgent) {
      return navigator.userAgent.slice(0, 96);
    }
    return 'Umstieg Web Browser';
  }

  async getStoredValue(key: string): Promise<string | null> {
    const prefs = this.cap?.Plugins?.['Preferences'];
    if (prefs?.['get']) {
      try {
        const res = (await prefs['get']({ key })) as { value?: string | null };
        return res?.value ?? null;
      } catch {
        return null;
      }
    }
    try {
      return window.localStorage.getItem(key);
    } catch {
      return null;
    }
  }

  async setStoredValue(key: string, value: string): Promise<void> {
    const prefs = this.cap?.Plugins?.['Preferences'];
    if (prefs?.['set']) {
      try {
        await prefs['set']({ key, value });
        return;
      } catch {
        return;
      }
    }
    try {
      window.localStorage.setItem(key, value);
    } catch {
      return;
    }
  }

  async removeStoredValue(key: string): Promise<void> {
    const prefs = this.cap?.Plugins?.['Preferences'];
    if (prefs?.['remove']) {
      try {
        await prefs['remove']({ key });
        return;
      } catch {
        return;
      }
    }
    try {
      window.localStorage.removeItem(key);
    } catch {
      return;
    }
  }

  async openOidcUrl(startPath: string): Promise<void> {
    const target = this.apiUrl(startPath);
    const browserPlugin = this.cap?.Plugins?.['Browser'];
    if (this.isNativeApp() && browserPlugin?.['open']) {
      try {
        await browserPlugin['open']({ url: target, presentationStyle: 'popover' });
        return;
      } catch {
        window.location.href = target;
        return;
      }
    }
    window.location.href = target;
  }

  registerDeepLinkHandler(callback: (url: string) => void): void {
    const appPlugin = this.cap?.Plugins?.['App'];
    if (this.isNativeApp() && appPlugin?.['addListener']) {
      void appPlugin['addListener']('appUrlOpen', (event: unknown) => {
        const url = (event as { url?: string })?.url;
        if (url) {
          callback(url);
        }
      });
    }
  }

  async triggerHaptic(style: 'light' | 'medium' = 'light'): Promise<void> {
    const haptics = this.cap?.Plugins?.['Haptics'];
    if (this.isNativeApp() && haptics?.['impact']) {
      try {
        await haptics['impact']({ style: style === 'medium' ? 'MEDIUM' : 'LIGHT' });
        return;
      } catch {
        return;
      }
    }
    try {
      if (typeof navigator !== 'undefined' && 'vibrate' in navigator) {
        navigator.vibrate(style === 'medium' ? 28 : 14);
      }
    } catch {
      return;
    }
  }

  async requestNotificationPermission(): Promise<'granted' | 'denied' | 'default'> {
    const localPlugin = this.cap?.Plugins?.['LocalNotifications'];
    if (this.isNativeApp() && localPlugin?.['requestPermissions']) {
      try {
        const res = (await localPlugin['requestPermissions']()) as { display?: string };
        return res?.display === 'granted' ? 'granted' : 'denied';
      } catch {
        return 'denied';
      }
    }
    if (typeof window !== 'undefined' && 'Notification' in window) {
      if (Notification.permission === 'granted') {
        return 'granted';
      }
      try {
        return await Notification.requestPermission();
      } catch {
        return 'denied';
      }
    }
    return 'denied';
  }

  async scheduleLocalTripAlerts(trip: SavedTripRecord): Promise<void> {
    const localPlugin = this.cap?.Plugins?.['LocalNotifications'];
    if (!this.isNativeApp() || !localPlugin?.['schedule']) {
      return;
    }
    const depMs = Date.parse(trip.plannedDepartureIso);
    if (!Number.isFinite(depMs)) {
      return;
    }
    const now = Date.now();
    const notifications = (trip.alertLeadMinutes ?? [])
      .map((lead, idx) => {
        const fireMs = depMs - lead * 60_000;
        if (fireMs <= now + 5_000) {
          return null;
        }
        const id = this.stableNotificationId(trip.id, idx);
        const body =
          lead >= 1440
            ? `Tomorrow · ${trip.title} departs at ${new Date(depMs).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}.`
            : `Leave in ${lead} min · Tap to start Go mode for ${trip.title}.`;
        return {
          id,
          title: `Umstieg · ${trip.title}`,
          body,
          schedule: { at: new Date(fireMs), allowWhileIdle: true },
          extra: { tripId: trip.id, openUrl: `/go/${trip.id}` },
        };
      })
      .filter((item): item is NonNullable<typeof item> => item !== null);

    if (notifications.length === 0) {
      return;
    }
    try {
      await localPlugin['schedule']({ notifications });
    } catch {
      return;
    }
  }

  async cancelLocalTripAlerts(tripId: string): Promise<void> {
    const localPlugin = this.cap?.Plugins?.['LocalNotifications'];
    if (!this.isNativeApp() || !localPlugin?.['cancel']) {
      return;
    }
    const notifications = [0, 1, 2, 3, 4, 5].map((idx) => ({
      id: this.stableNotificationId(tripId, idx),
    }));
    try {
      await localPlugin['cancel']({ notifications });
    } catch {
      return;
    }
  }

  async showImmediateNotification(title: string, body: string, openUrl: string): Promise<void> {
    if (typeof window === 'undefined') {
      return;
    }
    if ('serviceWorker' in navigator) {
      try {
        const reg = await navigator.serviceWorker.getRegistration();
        if (reg && Notification.permission === 'granted') {
          await reg.showNotification(title, {
            body,
            tag: openUrl,
            data: { openUrl },
          });
          return;
        }
      } catch {
        void 0;
      }
    }
    if ('Notification' in window && Notification.permission === 'granted') {
      try {
        const n = new Notification(title, { body });
        n.onclick = () => {
          window.focus();
          if (openUrl.startsWith('/')) {
            window.history.pushState({}, '', openUrl);
            window.dispatchEvent(new CustomEvent('umstieg:open-url', { detail: openUrl }));
          }
        };
      } catch {
        return;
      }
    }
  }

  private stableNotificationId(tripId: string, idx: number): number {
    let hash = 2166136261;
    const raw = `${tripId}:${idx}`;
    for (let i = 0; i < raw.length; i += 1) {
      hash ^= raw.charCodeAt(i);
      hash = Math.imul(hash, 16777619);
    }
    return Math.abs(hash) % 2_000_000_000;
  }
}
