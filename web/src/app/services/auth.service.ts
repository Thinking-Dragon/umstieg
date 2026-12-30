import { Injectable, computed, inject, signal } from '@angular/core';
import { HttpClient, HttpHeaders } from '@angular/common/http';
import { firstValueFrom } from 'rxjs';
import {
  AuthTokenResponse,
  PublicAuthConfig,
  UserProfile,
} from '../models/account.model';
import { PlatformService } from './platform.service';

const REFRESH_TOKEN_STORAGE_KEY = 'umstieg_refresh_token_v1';

@Injectable({ providedIn: 'root' })
export class AuthService {
  private readonly http = inject(HttpClient);
  private readonly platform = inject(PlatformService);

  readonly authConfig = signal<PublicAuthConfig>({
    mode: 'optional',
    databaseReady: false,
    localEnabled: true,
    localAllowSignup: true,
    providers: [],
  });
  readonly user = signal<UserProfile | null>(null);
  readonly accessToken = signal<string | null>(null);
  readonly initialized = signal<boolean>(false);
  readonly modalOpen = signal<boolean>(false);
  readonly modalContext = signal<string>('');
  readonly error = signal<string | null>(null);
  readonly busy = signal<boolean>(false);

  readonly isAuthenticated = computed<boolean>(() => this.user() !== null);
  readonly accountsEnabled = computed<boolean>(
    () => this.authConfig().mode !== 'disabled' && this.authConfig().databaseReady,
  );
  readonly isRequiredUnauthenticated = computed<boolean>(
    () =>
      this.initialized() &&
      this.authConfig().mode === 'required' &&
      !this.isAuthenticated(),
  );

  private pendingAction: (() => void) | null = null;
  private refreshTimer: ReturnType<typeof setTimeout> | null = null;

  constructor() {
    this.platform.registerDeepLinkHandler((url) => {
      void this.handleDeepLink(url);
    });
  }

  setAuthConfig(cfg: PublicAuthConfig | undefined): void {
    if (!cfg) {
      return;
    }
    this.authConfig.set(cfg);
    if (cfg.mode === 'required' && this.initialized() && !this.isAuthenticated()) {
      this.openModal('Sign in to access this Umstieg deployment.');
    }
  }

  async initialize(): Promise<void> {
    if (this.initialized()) {
      return;
    }
    try {
      await this.consumeUrlCallbackTokens();
      if (!this.accessToken()) {
        await this.trySilentRefresh();
      }
    } finally {
      this.initialized.set(true);
      if (this.authConfig().mode === 'required' && !this.isAuthenticated()) {
        this.openModal('Sign in to access this Umstieg deployment.');
      }
    }
  }

  authHeaders(): HttpHeaders {
    let headers = new HttpHeaders();
    const token = this.accessToken();
    if (token) {
      headers = headers.set('Authorization', `Bearer ${token}`);
    }
    return headers;
  }

  openModal(context = ''): void {
    this.error.set(null);
    this.modalContext.set(context);
    this.modalOpen.set(true);
  }

  closeModal(): void {
    if (this.authConfig().mode === 'required' && !this.isAuthenticated()) {
      return;
    }
    this.modalOpen.set(false);
    this.error.set(null);
    this.pendingAction = null;
  }

  requireAuth(reason: string, action: () => void): void {
    if (this.isAuthenticated()) {
      action();
      return;
    }
    this.pendingAction = action;
    this.openModal(reason);
  }

  async registerLocal(
    email: string,
    password: string,
    displayName: string,
  ): Promise<boolean> {
    this.busy.set(true);
    this.error.set(null);
    try {
      const resp = await firstValueFrom(
        this.http.post<AuthTokenResponse>(
          this.platform.apiUrl('/api/v1/auth/register'),
          {
            email: email.trim(),
            password,
            displayName: displayName.trim(),
            clientKind: this.platform.clientKind(),
            deviceName: this.platform.deviceLabel(),
          },
          { withCredentials: !this.platform.isNativeApp() },
        ),
      );
      await this.applyAuthResponse(resp);
      return true;
    } catch (err) {
      this.error.set(this.extractErrorMessage(err, 'Could not create account.'));
      return false;
    } finally {
      this.busy.set(false);
    }
  }

  async loginLocal(email: string, password: string): Promise<boolean> {
    this.busy.set(true);
    this.error.set(null);
    try {
      const resp = await firstValueFrom(
        this.http.post<AuthTokenResponse>(
          this.platform.apiUrl('/api/v1/auth/login'),
          {
            email: email.trim(),
            password,
            clientKind: this.platform.clientKind(),
            deviceName: this.platform.deviceLabel(),
          },
          { withCredentials: !this.platform.isNativeApp() },
        ),
      );
      await this.applyAuthResponse(resp);
      return true;
    } catch (err) {
      this.error.set(this.extractErrorMessage(err, 'Invalid email or password.'));
      return false;
    } finally {
      this.busy.set(false);
    }
  }

  async startGoogleOidc(linkExisting = false): Promise<void> {
    const client = this.platform.clientKind();
    const redirect = this.platform.isNativeApp()
      ? 'umstieg://auth/callback'
      : window.location.pathname || '/';
    const qs = new URLSearchParams({
      client,
      redirect,
      ...(linkExisting ? { link: 'true' } : {}),
    });
    await this.platform.openOidcUrl(`/api/v1/auth/oidc/google/start?${qs.toString()}`);
  }

  async trySilentRefresh(): Promise<boolean> {
    try {
      const storedRefresh = this.platform.isNativeApp()
        ? await this.platform.getStoredValue(REFRESH_TOKEN_STORAGE_KEY)
        : null;
      if (this.platform.isNativeApp() && !storedRefresh) {
        return false;
      }
      const body = storedRefresh
        ? { refreshToken: storedRefresh, clientKind: 'android' }
        : {};
      const resp = await firstValueFrom(
        this.http.post<AuthTokenResponse>(
          this.platform.apiUrl('/api/v1/auth/refresh'),
          body,
          { withCredentials: !this.platform.isNativeApp() },
        ),
      );
      await this.applyAuthResponse(resp, false);
      return true;
    } catch {
      this.clearLocalSession();
      return false;
    }
  }

  async logout(): Promise<void> {
    const storedRefresh = this.platform.isNativeApp()
      ? await this.platform.getStoredValue(REFRESH_TOKEN_STORAGE_KEY)
      : null;
    try {
      await firstValueFrom(
        this.http.post(
          this.platform.apiUrl('/api/v1/auth/logout'),
          storedRefresh ? { refreshToken: storedRefresh } : {},
          {
            headers: this.authHeaders(),
            withCredentials: !this.platform.isNativeApp(),
          },
        ),
      );
    } catch {
      void 0;
    }
    await this.platform.removeStoredValue(REFRESH_TOKEN_STORAGE_KEY);
    this.clearLocalSession();
    if (this.authConfig().mode === 'required') {
      this.openModal('Sign in to access this Umstieg deployment.');
    }
  }

  async updateDisplayName(displayName: string): Promise<boolean> {
    if (!this.isAuthenticated()) {
      return false;
    }
    try {
      const profile = await firstValueFrom(
        this.http.patch<UserProfile>(
          this.platform.apiUrl('/api/v1/me'),
          { displayName: displayName.trim() },
          {
            headers: this.authHeaders(),
            withCredentials: !this.platform.isNativeApp(),
          },
        ),
      );
      this.user.set(profile);
      return true;
    } catch {
      return false;
    }
  }

  private async handleDeepLink(url: string): Promise<void> {
    if (!url.includes('auth/callback')) {
      return;
    }
    const hashIdx = url.indexOf('#');
    if (hashIdx < 0) {
      return;
    }
    const params = new URLSearchParams(url.slice(hashIdx + 1));
    const access = params.get('accessToken');
    const refresh = params.get('refreshToken');
    if (access && refresh) {
      this.accessToken.set(access);
      await this.platform.setStoredValue(REFRESH_TOKEN_STORAGE_KEY, refresh);
      await this.fetchMeAndComplete();
    }
  }

  private async consumeUrlCallbackTokens(): Promise<void> {
    if (typeof window === 'undefined') {
      return;
    }
    const url = new URL(window.location.href);
    const authErr = url.searchParams.get('authError');
    if (authErr) {
      this.error.set(authErr);
      this.modalOpen.set(true);
      url.searchParams.delete('authError');
      url.searchParams.delete('authCode');
      window.history.replaceState({}, '', url.pathname + url.search);
    }
    if (url.hash && url.hash.includes('accessToken=')) {
      const params = new URLSearchParams(url.hash.slice(1));
      const access = params.get('accessToken');
      const refresh = params.get('refreshToken');
      window.history.replaceState({}, '', url.pathname + url.search);
      if (access) {
        this.accessToken.set(access);
        if (refresh) {
          await this.platform.setStoredValue(REFRESH_TOKEN_STORAGE_KEY, refresh);
        }
        await this.fetchMeAndComplete();
      }
    }
  }

  private async fetchMeAndComplete(): Promise<void> {
    try {
      const profile = await firstValueFrom(
        this.http.get<UserProfile>(this.platform.apiUrl('/api/v1/me'), {
          headers: this.authHeaders(),
          withCredentials: !this.platform.isNativeApp(),
        }),
      );
      this.user.set(profile);
      this.modalOpen.set(false);
      this.scheduleRefresh(720);
      this.runPendingAction();
    } catch {
      this.clearLocalSession();
    }
  }

  private async applyAuthResponse(
    resp: AuthTokenResponse,
    closeModalAndRunPending = true,
  ): Promise<void> {
    this.accessToken.set(resp.accessToken);
    this.user.set(resp.user);
    if (resp.refreshToken) {
      await this.platform.setStoredValue(REFRESH_TOKEN_STORAGE_KEY, resp.refreshToken);
    }
    const refreshInSec = Math.max(60, (resp.expiresInSec || 900) - 120);
    this.scheduleRefresh(refreshInSec);
    if (closeModalAndRunPending) {
      this.modalOpen.set(false);
      this.error.set(null);
      this.runPendingAction();
    }
  }

  private runPendingAction(): void {
    const fn = this.pendingAction;
    this.pendingAction = null;
    if (fn) {
      fn();
    }
  }

  private scheduleRefresh(delaySec: number): void {
    if (this.refreshTimer) {
      clearTimeout(this.refreshTimer);
    }
    this.refreshTimer = setTimeout(() => {
      void this.trySilentRefresh();
    }, delaySec * 1000);
  }

  private clearLocalSession(): void {
    if (this.refreshTimer) {
      clearTimeout(this.refreshTimer);
      this.refreshTimer = null;
    }
    this.accessToken.set(null);
    this.user.set(null);
  }

  private extractErrorMessage(err: unknown, fallback: string): string {
    const e = err as { error?: { error?: string } | string; message?: string };
    if (e?.error && typeof e.error === 'object' && typeof e.error.error === 'string') {
      return e.error.error;
    }
    if (typeof e?.error === 'string' && e.error.trim()) {
      return e.error;
    }
    return fallback;
  }
}
