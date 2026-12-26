import { api } from '@/api/client';
import type { CountryData } from '@/api/types';

const names = new Intl.DisplayNames(['en'], { type: 'region' });
/** "Poland" for PL. */
export const countryName = (code: string) => names.of(code) ?? code;

export const loadCountries = () => api<CountryData>('GET', '/api/v1/utils/countries');

/** Whom the licence of the data wants to be named wherever something from it is shown. */
export function credit(type: string | null | undefined): { text: string; href: string } | null {
  if (type?.startsWith('DBIP')) return { text: 'IP Geolocation by DB-IP', href: 'https://db-ip.com' };
  if (/^Geo(Lite2|IP2)/.test(type ?? '')) return { text: 'GeoLite2 data created by MaxMind', href: 'https://www.maxmind.com' };
  return null;
}
