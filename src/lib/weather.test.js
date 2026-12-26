import { describe, expect, it } from 'vitest';
import { deg, rainUntil, wxDetail, wxInfo } from './weather.js';

describe('wxInfo', () => {
  it.each([
    [0, true, 'Despejado', 'sun'],
    [0, false, 'Despejado', 'moon'],
    [2, true, 'Parcialmente nublado', 'cloudSun'],
    [3, true, 'Nublado', 'cloud'],
    [45, true, 'Niebla', 'fog'],
    [53, true, 'Llovizna', 'rain'],
    [63, true, 'Lluvia', 'rain'],
    [82, true, 'Lluvia fuerte', 'rain'],
    [73, true, 'Nieve', 'snow'],
    [95, true, 'Tormenta', 'storm'],
  ])('code %i (day %s) → %s', (code, day, label, icon) => {
    expect(wxInfo(code, day)).toEqual({ label, icon });
  });

  it('an unknown code still gets an icon', () => {
    expect(wxInfo(null).icon).toBe('cloud');
  });
});

describe('wxDetail', () => {
  it('joins what is known', () => {
    expect(wxDetail({ max: 22.4, min: 11.6, rain_prob: 10 })).toBe('máx 22° · mín 12° · lluvia 10%');
    expect(wxDetail({ max: 22, min: null, rain_prob: null })).toBe('máx 22°');
  });
});

describe('deg / rainUntil', () => {
  it('formats', () => {
    expect(deg(-0.4)).toBe('0°');
    expect(deg(null)).toBe('');
    expect(rainUntil(25 * 60_000, 0)).toBe('en ~25 min');
    expect(rainUntil(0, 1000)).toBe('ya');
  });
});
