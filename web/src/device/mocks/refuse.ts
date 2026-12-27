import { HttpResponse } from 'msw';

/** A refusal shaped like the device's: its reason, and the request field it names. */
export function refuse(status: number, error: string, field: string | null = null): Response {
  return HttpResponse.json({ error, field }, { status });
}
