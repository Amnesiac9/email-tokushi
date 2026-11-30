// Wall-clock times in any IANA zone, with Intl only (no Temporal in WebKitGTK).

export function localZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
  } catch {
    return 'UTC';
  }
}

const FALLBACK_ZONES = [
  'Pacific/Honolulu', 'America/Anchorage', 'America/Los_Angeles', 'America/Denver', 'America/Phoenix',
  'America/Chicago', 'America/New_York', 'America/Halifax', 'America/Sao_Paulo', 'Atlantic/Azores', 'UTC',
  'Europe/London', 'Europe/Paris', 'Europe/Berlin', 'Europe/Athens', 'Europe/Moscow', 'Asia/Dubai',
  'Asia/Karachi', 'Asia/Kolkata', 'Asia/Dhaka', 'Asia/Bangkok', 'Asia/Shanghai', 'Asia/Singapore',
  'Asia/Tokyo', 'Australia/Adelaide', 'Australia/Sydney', 'Pacific/Auckland',
];

let zones: string[] | null = null;

/** Every zone the browser knows (a short list where it can't say). */
export function zoneList(): string[] {
  if (zones) return zones;
  try {
    const intl = Intl as unknown as { supportedValuesOf?: (key: string) => string[] };
    zones = intl.supportedValuesOf?.('timeZone') ?? FALLBACK_ZONES;
  } catch {
    zones = FALLBACK_ZONES;
  }
  if (!zones.includes('UTC')) zones = [...zones, 'UTC'];
  return zones;
}

const formatters = new Map<string, Intl.DateTimeFormat>();

function parts(instant: Date, zone: string): Record<string, number> {
  let f = formatters.get(zone);
  if (!f) {
    f = new Intl.DateTimeFormat('en-US', {
      timeZone: zone, hourCycle: 'h23',
      year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', second: '2-digit',
    });
    formatters.set(zone, f);
  }
  const out: Record<string, number> = {};
  for (const p of f.formatToParts(instant)) if (p.type !== 'literal') out[p.type] = Number(p.value);
  return out;
}

/** Minutes the zone is ahead of UTC at `instant`. */
export function zoneOffset(instant: Date, zone: string): number {
  const p = parts(instant, zone);
  const asUtc = Date.UTC(p.year, p.month - 1, p.day, p.hour % 24, p.minute, p.second);
  return Math.round((asUtc - Math.floor(instant.getTime() / 1000) * 1000) / 60_000);
}

const pad = (n: number) => String(n).padStart(2, '0');

/** `{ date: 'YYYY-MM-DD', time: 'HH:MM' }` of `instant` in `zone`. */
export function wallTime(instant: Date, zone: string): { date: string; time: string } {
  const p = parts(instant, zone);
  return { date: `${p.year}-${pad(p.month)}-${pad(p.day)}`, time: `${pad(p.hour % 24)}:${pad(p.minute)}` };
}

/** The instant a wall-clock `date` + `time` names in `zone` (a skipped hour moves forward). */
export function zonedInstant(date: string, time: string, zone: string): Date {
  const [y, mo, d] = date.split('-').map(Number);
  const [h, mi] = time.split(':').map(Number);
  const asUtc = Date.UTC(y, mo - 1, d, h, mi);
  // Guess with the offset there, then correct once (enough across DST changes).
  let instant = new Date(asUtc - zoneOffset(new Date(asUtc), zone) * 60_000);
  instant = new Date(asUtc - zoneOffset(instant, zone) * 60_000);
  return instant;
}

/** "(UTC−05:00) New York" for a picker. */
export function zoneLabel(zone: string, at = new Date()): string {
  const offset = zoneOffset(at, zone);
  const sign = offset < 0 ? '−' : '+';
  const abs = Math.abs(offset);
  const city = zone === 'UTC' ? 'Coordinated Universal Time' : zone.split('/').pop()!.replace(/_/g, ' ');
  return `(UTC${sign}${pad(Math.floor(abs / 60))}:${pad(abs % 60)}) ${city}`;
}
