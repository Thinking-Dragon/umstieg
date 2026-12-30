import { Injectable, inject } from '@angular/core';
import { HttpClient } from '@angular/common/http';
import { Observable } from 'rxjs';
import {
  FlightLookupRequest,
  FlightLookupResponse,
  MultiLegFlightRouteRequest,
  MultiLegFlightRouteResponse,
} from '../models/account.model';
import {
  PublicAirportsResponse,
  RouteQueryRequest,
  RouteQueryResponse,
} from '../models/routing.model';
import { AuthService } from './auth.service';
import { PlatformService } from './platform.service';

@Injectable({ providedIn: 'root' })
export class RoutingService {
  private readonly http = inject(HttpClient);
  private readonly platform = inject(PlatformService);
  private readonly auth = inject(AuthService);

  queryRoutes(request: RouteQueryRequest): Observable<RouteQueryResponse> {
    return this.http.post<RouteQueryResponse>(
      this.platform.apiUrl('/api/v1/routes'),
      request,
      {
        headers: this.auth.authHeaders(),
        withCredentials: !this.platform.isNativeApp(),
      },
    );
  }

  getFlightAirports(): Observable<PublicAirportsResponse> {
    return this.http.get<PublicAirportsResponse>(
      this.platform.apiUrl('/api/v1/flights/airports'),
      {
        headers: this.auth.authHeaders(),
        withCredentials: !this.platform.isNativeApp(),
      },
    );
  }

  lookupFlight(request: FlightLookupRequest): Observable<FlightLookupResponse> {
    return this.http.post<FlightLookupResponse>(
      this.platform.apiUrl('/api/v1/flights/lookup'),
      request,
      {
        headers: this.auth.authHeaders(),
        withCredentials: !this.platform.isNativeApp(),
      },
    );
  }

  planFromFlights(
    request: MultiLegFlightRouteRequest,
  ): Observable<MultiLegFlightRouteResponse> {
    return this.http.post<MultiLegFlightRouteResponse>(
      this.platform.apiUrl('/api/v1/routes/from-flights'),
      request,
      {
        headers: this.auth.authHeaders(),
        withCredentials: !this.platform.isNativeApp(),
      },
    );
  }
}
