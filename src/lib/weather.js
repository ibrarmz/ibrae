// Weather wording for the UI. Pure functions, tested in weather.test.js.

/** WMO weather code (Open-Meteo) → Spanish label and icon name. */
export function wxInfo(code, isDay = true) {
  const clear = isDay ? 'sun' : 'moon';
  if (code === 0) return { label: 'Despejado', icon: clear };
  if (code === 1) return { label: 'Mayormente despejado', icon: clear };
  if (code === 2) return { label: 'Parcialmente nublado', icon: isDay ? 'cloudSun' : 'cloud' };
  if (code === 3) return { label: 'Nublado', icon: 'cloud' };
  if (code === 45 || code === 48) return { label: 'Niebla', icon: 'fog' };
  if (code >= 51 && code <= 57) return { label: 'Llovizna', icon: 'rain' };
  if ((code >= 61 && code <= 67) || (code >= 80 && code <= 82)) return { label: code === 65 || code === 82 ? 'Lluvia fuerte' : 'Lluvia', icon: 'rain' };
  if ((code >= 71 && code <= 77) || code === 85 || code === 86) return { label: 'Nieve', icon: 'snow' };
  if (code >= 95) return { label: 'Tormenta', icon: 'storm' };
  return { label: '', icon: 'cloud' };
}

/** 18.4 → "18°" (null stays empty). */
export const deg = (t) => (t == null ? '' : `${Math.round(t)}°`);

/** The detail line under the temperature: "máx 22° · mín 12° · lluvia 10%". */
export function wxDetail(w) {
  return [w.max != null && `máx ${deg(w.max)}`, w.min != null && `mín ${deg(w.min)}`, w.rain_prob != null && `lluvia ${w.rain_prob}%`]
    .filter(Boolean)
    .join(' · ');
}

/** "en ~25 min" until rain starts; "ya" once it should have started. */
export function rainUntil(at, now) {
  const m = Math.round((at - now) / 60_000);
  return m <= 0 ? 'ya' : `en ~${m} min`;
}

const DAY_NAMES = ['Dom', 'Lun', 'Mar', 'Mié', 'Jue', 'Vie', 'Sáb'];

/** A forecast slot's hour: "17:00", or "5 p.m." with a 12-hour clock. */
export function hourTag(at, h12) {
  const h = new Date(at).getHours();
  if (!h12) return `${String(h).padStart(2, '0')}:00`;
  return `${h % 12 || 12} ${h < 12 ? 'a.m.' : 'p.m.'}`;
}

/** A forecast day: "Mañana" for tomorrow, else the short weekday ("Lun"). */
export function dayTag(at, now) {
  const d = new Date(at);
  const tomorrow = new Date(now);
  tomorrow.setDate(tomorrow.getDate() + 1);
  return d.toDateString() === tomorrow.toDateString() ? 'Mañana' : DAY_NAMES[d.getDay()];
}

/** settings.clock → 12-hour? 'auto' asks the engine, like fmt.hm does. */
export function uses12h(clock) {
  if (clock === '12' || clock === '24') return clock === '12';
  const cycle = new Intl.DateTimeFormat('es-MX', { hour: 'numeric' }).resolvedOptions().hourCycle;
  return cycle === 'h12' || cycle === 'h11';
}
