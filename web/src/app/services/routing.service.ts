import { Injectable, inject } from '@angular/core';
import { HttpClient } from '@angular/common/http';
import { Observable } from 'rxjs';
import {
  PublicAirportsResponse,
  RouteQueryRequest,
  RouteQueryResponse,
} from '../models/routing.model';

@Injectable({ providedIn: 'root' })
export class RoutingService {
  private readonly http = inject(HttpClient);

  readonly apiEndpoint = '/api/v1/routes';
  readonly airportsEndpoint = '/api/v1/flights/airports';

  queryRoutes(request: RouteQueryRequest): Observable<RouteQueryResponse> {
    return this.http.post<RouteQueryResponse>(this.apiEndpoint, request);
  }

  getFlightAirports(): Observable<PublicAirportsResponse> {
    return this.http.get<PublicAirportsResponse>(this.airportsEndpoint);
  }
}
