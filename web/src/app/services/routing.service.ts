import { Injectable, inject } from '@angular/core';
import { HttpClient } from '@angular/common/http';
import { Observable } from 'rxjs';
import {
  RouteQueryRequest,
  RouteQueryResponse,
} from '../models/routing.model';

@Injectable({ providedIn: 'root' })
export class RoutingService {
  private readonly http = inject(HttpClient);

  readonly apiEndpoint = '/api/v1/routes';

  queryRoutes(request: RouteQueryRequest): Observable<RouteQueryResponse> {
    return this.http.post<RouteQueryResponse>(this.apiEndpoint, request);
  }
}
