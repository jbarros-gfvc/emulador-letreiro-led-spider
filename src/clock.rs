//! Relógio interno do painel Spider (sincronizável via CMD 0x88 ou relógio local do SO).

use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelDateTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

#[derive(Debug, Clone, Default)]
pub struct PanelClock {
    synced: Option<(PanelDateTime, Instant)>,
}

impl PanelClock {
    /// Sincroniza o relógio interno do painel com data/hora recebida via protocolo (`CMD 0x88`).
    pub fn set(&mut self, dt: PanelDateTime) {
        self.synced = Some((dt, Instant::now()));
    }

    /// Retorna data/hora atual do painel (avançando em tempo real a partir do último SetClock ou SO).
    pub fn now(&self) -> PanelDateTime {
        if let Some((base, set_at)) = self.synced {
            return advance_datetime(base, set_at.elapsed().as_secs());
        }
        system_local_datetime()
    }

    pub fn format_time(&self) -> String {
        let dt = self.now();
        format!("{:02}:{:02}", dt.hour, dt.minute)
    }

    pub fn format_date(&self) -> String {
        let dt = self.now();
        format!("{:02}/{:02}/{:02}", dt.day, dt.month, dt.year % 100)
    }
}

/// Faz parse dos 8 bytes do comando CRC16 `CMD 0x88 (SetClock)`.
/// Ordem enviada pelo SpiderMessageEditor: `[ss, mm, HH, dayOfWeek, dd, MM, yyyy_hi, yyyy_lo]`.
pub fn parse_set_clock_crc16(data: &[u8]) -> Option<PanelDateTime> {
    if data.len() < 8 {
        return None;
    }
    let second = data[0];
    let minute = data[1];
    let hour = data[2];
    let day = data[4];
    let month = data[5];

    let be_year = ((data[6] as u16) << 8) | (data[7] as u16);
    let year = if (1970..=2100).contains(&be_year) {
        be_year
    } else if (19..=21).contains(&data[6]) && data[7] <= 99 {
        (data[6] as u16) * 100 + (data[7] as u16)
    } else {
        2000u16.saturating_add(data[7] as u16)
    };

    if second > 59 || minute > 59 || hour > 23 || !(1..=31).contains(&day) || !(1..=12).contains(&month) {
        return None;
    }

    Some(PanelDateTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
    })
}

fn advance_datetime(mut dt: PanelDateTime, elapsed_secs: u64) -> PanelDateTime {
    let total_secs = (dt.hour as u64) * 3600 + (dt.minute as u64) * 60 + (dt.second as u64) + elapsed_secs;
    let extra_days = total_secs / 86_400;
    let rem = total_secs % 86_400;
    dt.hour = (rem / 3600) as u8;
    dt.minute = ((rem % 3600) / 60) as u8;
    dt.second = (rem % 60) as u8;

    for _ in 0..extra_days {
        let dim = days_in_month(dt.year, dt.month);
        if dt.day < dim {
            dt.day += 1;
        } else {
            dt.day = 1;
            if dt.month < 12 {
                dt.month += 1;
            } else {
                dt.month = 1;
                dt.year = dt.year.saturating_add(1);
            }
        }
    }
    dt
}

fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
            if leap { 29 } else { 28 }
        }
        _ => 30,
    }
}

#[cfg(windows)]
fn system_local_datetime() -> PanelDateTime {
    #[repr(C)]
    struct WinSystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(lp_system_time: *mut WinSystemTime);
    }

    let mut st = WinSystemTime {
        year: 2026,
        month: 1,
        day_of_week: 0,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
        milliseconds: 0,
    };
    unsafe {
        GetLocalTime(&mut st);
    }
    PanelDateTime {
        year: st.year,
        month: st.month as u8,
        day: st.day as u8,
        hour: st.hour as u8,
        minute: st.minute as u8,
        second: st.second as u8,
    }
}

#[cfg(not(windows))]
fn system_local_datetime() -> PanelDateTime {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    advance_datetime(
        PanelDateTime {
            year: 1970,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        },
        secs,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_set_clock_crc16() {
        // 14:35:20 de 09/12/2026 (2026 = 0x07EA)
        let data = [20, 35, 14, 3, 9, 12, 0x07, 0xEA];
        let dt = parse_set_clock_crc16(&data).unwrap();
        assert_eq!(dt.year, 2026);
        assert_eq!(dt.month, 12);
        assert_eq!(dt.day, 9);
        assert_eq!(dt.hour, 14);
        assert_eq!(dt.minute, 35);
        assert_eq!(dt.second, 20);
    }

    #[test]
    fn test_advance_datetime_rollover() {
        let base = PanelDateTime {
            year: 2026,
            month: 12,
            day: 31,
            hour: 23,
            minute: 59,
            second: 50,
        };
        let next = advance_datetime(base, 15);
        assert_eq!(next.year, 2027);
        assert_eq!(next.month, 1);
        assert_eq!(next.day, 1);
        assert_eq!(next.hour, 0);
        assert_eq!(next.minute, 0);
        assert_eq!(next.second, 5);
    }
}
