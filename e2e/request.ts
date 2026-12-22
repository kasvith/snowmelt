// The two `request` functions of docs/api-client.md, type-checked against a built package.
import type { Request } from './brokerage/src/index';

/** Plain `fetch`: JSON in and out, a bearer token, an error for every answer that is not 2xx. */
export const fetchRequest =
  (baseUrl: string, token: () => string | null): Request =>
  async ({ method, path, query, body, signal }) => {
    const url = new URL(path, baseUrl);
    for (const [name, value] of Object.entries(query ?? {})) {
      for (const one of [value].flat()) url.searchParams.append(name, String(one));
    }
    const bearer = token();
    const response = await fetch(url, {
      method,
      headers: {
        ...(body === undefined ? {} : { 'content-type': 'application/json' }),
        ...(bearer ? { authorization: `Bearer ${bearer}` } : {}),
      },
      body: body === undefined ? null : JSON.stringify(body),
      signal: signal ?? null,
    });
    if (!response.ok) throw new Error(`${method} ${path}: ${response.status}`);
    return response.status === 204 ? null : response.json();
  };

interface Config {
  params: Record<string, unknown> | undefined;
  queries: Record<string, unknown> | undefined;
  signal: AbortSignal | undefined;
}
/** A client with one method per operation: a GET takes the config, any other the body first. */
export type Client = Record<string, (first: unknown, config?: Config) => Promise<unknown>>;

/** An existing client: it fills in the path itself, so it gets `params` and never `path`. */
export const clientRequest =
  (client: Client): Request =>
  async ({ operation, method, params, query, body, signal }) => {
    const send = client[operation];
    if (!send) throw new Error(`the client has no ${operation}`);
    const config = { params, queries: query, signal };
    return method === 'GET' ? send(config) : send(body, config);
  };
