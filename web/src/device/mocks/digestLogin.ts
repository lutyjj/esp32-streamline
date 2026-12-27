import { HttpResponse } from 'msw';
import { DIGEST_USERNAME, digestResponse, parseDigestFields } from '../lib/digest';

/** The realm the firmware names in every digest challenge. */
const DIGEST_REALM = 'streamline';

/**
 * The firmware's digest check of the admin key: an RFC 7616 response over the
 * live nonce, with a count that only rises.
 */
export class DigestLogin {
  /** The nonce of the last challenge and its accepted count, as the firmware tracks. */
  private nonce: { value: string; lastNc: number } | null = null;
  private nonceSerial = 0;

  /** The accepted key is null while the device has none, and then every request passes. */
  constructor(public adminKey: string | null) {}

  /** The challenge for a request without the admin key; null when the request has it. */
  deny(request: Request): Response | null {
    if (!this.adminKey) return null;
    const fields = parseDigestFields(request.headers.get('authorization'));
    if (!fields) return this.challenge();
    const url = new URL(request.url);
    const uri = url.pathname + url.search;
    const nc = fields.get('nc') ?? '';
    const count = Number.parseInt(nc, 16);
    if (
      fields.get('username') !== DIGEST_USERNAME ||
      fields.get('realm') !== DIGEST_REALM ||
      fields.get('uri') !== uri ||
      fields.get('algorithm') !== 'SHA-256' ||
      fields.get('qop') !== 'auth' ||
      !this.nonce ||
      fields.get('nonce') !== this.nonce.value ||
      !Number.isFinite(count) ||
      count <= this.nonce.lastNc
    ) {
      return this.challenge();
    }
    const expected = digestResponse(
      DIGEST_USERNAME,
      DIGEST_REALM,
      this.adminKey,
      request.method,
      uri,
      this.nonce.value,
      nc,
      fields.get('cnonce') ?? '',
    );
    if (fields.get('response') !== expected) return this.challenge();
    this.nonce.lastNc = count;
    return null;
  }

  /**
   * 401 with a fresh nonce, the header shape the firmware sends. The previous
   * nonce ends, as the firmware's bounded nonce table eventually does.
   */
  private challenge(): Response {
    this.nonceSerial += 1;
    this.nonce = { value: `mock-nonce-${this.nonceSerial}`, lastNc: 0 };
    return HttpResponse.json(
      { error: 'unauthorized' },
      {
        status: 401,
        headers: {
          'WWW-Authenticate': `Digest realm="${DIGEST_REALM}", qop="auth", algorithm=SHA-256, nonce="${this.nonce.value}"`,
        },
      },
    );
  }
}
