//! Market, Capital Build projects, and contractor scorecard KPI generators.

use crate::calendar::{last_day, market_window, ymd, MARKET_MONTHS, MARKET_START_YEAR};
use crate::pools;
use crate::sql::{col, fk, fk_nul, fk_text, nul, Table, Ty, Val};
use crate::world::World;

const PHASES: &[&str] = &[
    "Permitting",
    "Civil",
    "Electrical",
    "Interconnect",
    "Commissioning",
];

impl World {
    pub(crate) fn gen_market_price(&mut self) -> Table {
        let mut t = Table::new(
            "market_price",
            vec![
                fk("index_id", "commodity_index", "index_id"),
                col("price_date", Ty::Date),
                col("open", Ty::Numeric(10, 4)),
                col("high", Ty::Numeric(10, 4)),
                col("low", Ty::Numeric(10, 4)),
                col("close", Ty::Numeric(10, 4)),
                col("volume_mwh", Ty::BigInt),
            ],
        )
        .with_pk(vec!["index_id", "price_date"]);

        let (start, end) = market_window();
        // Base prices: ERCOT ($/MWh), Germany Baseload (EUR/MWh), EU Carbon (EUR/t), US REC ($/MWh).
        let bases = [48.0f64, 72.0, 64.0, 14.5];
        // Deliberate mid-2022 July-August heatwave spike for OHLC Stock chart (R13).
        let spike_lo = ymd(2022, 6, 15);
        let spike_hi = ymd(2022, 9, 10);
        for (idx, base) in bases.iter().enumerate() {
            let index_id = idx as i64 + 1;
            let mut close = *base;
            for day in start..=end {
                let open = close;
                let revert = (*base - open) * 0.025;
                let spike = if (spike_lo..=spike_hi).contains(&day) {
                    base * 0.016
                } else {
                    0.0
                };
                let drift = self.rng.normal(0.0, base * 0.018) + revert + spike;
                close = (open + drift).max(base * 0.25);
                let hi = open.max(close) * (1.0 + self.rng.real(0.0, 0.03));
                let lo = open.min(close) * (1.0 - self.rng.real(0.0, 0.03));
                let volume = self.rng.int(25_000, 4_500_000);
                t.push(vec![
                    Val::Int(index_id),
                    Val::Date(day),
                    dec4(open),
                    dec4(hi),
                    dec4(lo),
                    dec4(close),
                    Val::Int(volume),
                ]);
            }
        }
        t
    }

    pub(crate) fn gen_exchange_rate(&mut self) -> Table {
        let mut t = Table::new(
            "exchange_rate",
            vec![
                fk_text("currency_code", "currency", "currency_code", 3),
                col("rate_date", Ty::Date),
                col("rate_to_usd", Ty::Numeric(14, 8)),
            ],
        )
        .with_pk(vec!["currency_code", "rate_date"]);

        for (code, ..) in pools::CURRENCIES {
            let base = base_rate(code);
            let mut rate = base;
            for m in 0..MARKET_MONTHS {
                let (y, mo) = (MARKET_START_YEAR + m / 12, m % 12 + 1);
                let date = ymd(y, mo as u32, 1);
                if *code == "USD" {
                    rate = 1.0;
                } else {
                    let revert = (base - rate) * 0.05;
                    rate = (rate + self.rng.normal(0.0, base * 0.02) + revert).max(base * 0.5);
                }
                t.push(vec![
                    Val::Text((*code).into()),
                    Val::Date(date),
                    Val::Dec((rate * 100_000_000.0).round() as i64, 8),
                ]);
            }
        }
        t
    }

    pub(crate) fn gen_projects(&mut self) -> (Table, Table) {
        let mut projects = Table::new(
            "project",
            vec![
                col("project_id", Ty::Int),
                col("name", Ty::Varchar(120)),
                fk("site_id", "site", "site_id"),
                fk("region_id", "region", "region_id"),
                fk("project_manager_id", "employee", "employee_id"),
                col("start_date", Ty::Date),
                col("planned_end_date", Ty::Date),
                nul("actual_end_date", Ty::Date),
                col("budget", Ty::Numeric(16, 2)),
                col("actual_spend", Ty::Numeric(16, 2)),
                fk_text("currency_code", "currency", "currency_code", 3),
                col("status_id", Ty::Int),
            ],
        );
        let mut tasks = Table::new(
            "project_task",
            vec![
                col("task_id", Ty::Int),
                fk("project_id", "project", "project_id"),
                col("name", Ty::Varchar(120)),
                col("start_date", Ty::Date),
                col("end_date", Ty::Date),
                col("pct_complete", Ty::Numeric(5, 2)),
                fk_nul("predecessor_task_id", "project_task", "task_id"),
                fk("assigned_to", "employee", "employee_id"),
                col("phase", Ty::Varchar(48)),
            ],
        );

        let count = 12 * self.sizing_factor();
        let mut task_id = 0i64;
        for i in 0..count {
            let pid = i as i64 + 1;
            let site = *self.rng.pick(&self.sites.clone());
            let pm = *self.rng.pick(&self.project_managers.clone());
            let start =
                self.rng
                    .int(ymd(2021, 1, 1) as i64, ymd(2023, 6, 30) as i64) as i32;
            let duration = self.rng.int(180, 900) as i32;
            let planned_end = start + duration;
            let complete = planned_end < last_day() && self.rng.chance(0.5);
            let actual_end = if complete {
                Val::Date(planned_end + self.rng.int(-30, 60) as i32)
            } else {
                Val::Null
            };
            // Bare integer status: 1=PLANNED, 2=ACTIVE, 3=DONE, 4=ON_HOLD.
            let status = if complete {
                3
            } else if start > last_day() {
                1
            } else if self.rng.chance(0.18) {
                4
            } else {
                2
            };
            let head = *self.rng.pick(pools::COMPANY_HEADS);
            let kind = match site.source_id {
                1 => "Solar & BESS Build",
                2 => "Wind Turbine Expansion",
                3 => "Grid Battery Interconnect",
                _ => "Hydro Modernization",
            };
            let budget_f = self.rng.real(1_500_000.0, 65_000_000.0);
            // ~30% of projects overrun budget so R18 Alert Crimson variance highlights cleanly.
            let spend_ratio = if i % 3 == 0 {
                self.rng.real(1.06, 1.24)
            } else {
                self.rng.real(0.68, 0.98)
            };
            let actual_f = budget_f * spend_ratio;
            let ccy = *self.rng.pick(&self.currencies.clone());
            projects.push(vec![
                Val::Int(pid),
                Val::Text(format!("{head} {kind} Phase {}", 1 + (i % 3))),
                Val::Int(site.id),
                Val::Int(site.region_id),
                Val::Int(pm),
                Val::Date(start),
                Val::Date(planned_end),
                actual_end,
                Val::Dec((budget_f * 100.0).round() as i64, 2),
                Val::Dec((actual_f * 100.0).round() as i64, 2),
                Val::Text(ccy.into()),
                Val::Int(status),
            ]);

            let n = self.rng.int(8, 14);
            let mut cursor = start;
            let mut prev: Option<i64> = None;
            for k in 0..n {
                task_id += 1;
                let phase = PHASES[(k as usize) % PHASES.len()];
                let len = self.rng.int(12, 85) as i32;
                let t_start = cursor.min(planned_end);
                let t_end = (t_start + len).min(planned_end);
                cursor = t_end + self.rng.int(0, 10) as i32;
                let pct = if t_end < last_day() {
                    self.dec(65.0, 100.0, 2)
                } else if t_start < last_day() {
                    self.dec(5.0, 80.0, 2)
                } else {
                    Val::Dec(0, 2)
                };
                let assignee = *self.rng.pick(&self.project_managers.clone());
                tasks.push(vec![
                    Val::Int(task_id),
                    Val::Int(pid),
                    Val::Text(format!("{phase} — Milestone {}", k + 1)),
                    Val::Date(t_start),
                    Val::Date(t_end),
                    pct,
                    prev.map(Val::Int).unwrap_or(Val::Null),
                    Val::Int(assignee),
                    Val::Text(phase.into()),
                ]);
                prev = Some(task_id);
            }
        }
        (projects, tasks)
    }

    pub(crate) fn gen_contractor_scorecard(&mut self) -> Table {
        let mut t = Table::new(
            "contractor_scorecard",
            vec![
                col("scorecard_id", Ty::Int),
                fk("contractor_id", "contractor", "contractor_id"),
                col("period_month", Ty::Date),
                col("on_time_pct", Ty::Numeric(5, 2)),
                col("rework_rate", Ty::Numeric(5, 3)),
                col("cost_index", Ty::Numeric(6, 2)),
                col("crew_utilization", Ty::Numeric(5, 2)),
                col("safety_incidents", Ty::Int),
            ],
        );
        let mut sid = 0i64;
        for c in self.contractors.clone() {
            // Contractor 1 is the deliberate SLA laggard for Radar & Gauge (R09).
            let laggard = c.id == 1;
            for m in 0..MARKET_MONTHS {
                sid += 1;
                let (y, mo) = (MARKET_START_YEAR + m / 12, m % 12 + 1);
                let date = ymd(y, mo as u32, 1);
                let on_time = if laggard {
                    self.dec_normal(66.5, 5.5, 45.0, 80.0, 2)
                } else {
                    self.dec_normal(94.5, 3.5, 80.0, 99.9, 2)
                };
                let rework = if laggard {
                    self.dec_normal(9.4, 2.1, 4.0, 16.0, 3)
                } else {
                    self.dec_normal(1.2, 0.5, 0.0, 3.5, 3)
                };
                let cost_index = if laggard {
                    self.dec_normal(124.0, 8.0, 105.0, 150.0, 2)
                } else {
                    self.dec_normal(99.5, 7.5, 82.0, 120.0, 2)
                };
                let utilization = self.dec_normal(81.0, 9.0, 50.0, 99.0, 2);
                let incidents = if laggard {
                    self.rng.poisson(4.5)
                } else {
                    self.rng.poisson(0.4)
                };
                t.push(vec![
                    Val::Int(sid),
                    Val::Int(c.id),
                    Val::Date(date),
                    on_time,
                    rework,
                    cost_index,
                    utilization,
                    Val::Int(incidents),
                ]);
            }
        }
        t
    }

    fn sizing_factor(&self) -> usize {
        (self.sizing.contractors / 40).max(1)
    }
}

fn dec4(x: f64) -> Val {
    Val::Dec((x * 10_000.0).round() as i64, 4)
}

fn base_rate(code: &str) -> f64 {
    match code {
        "USD" => 1.0,
        "EUR" => 0.92,
        "GBP" => 0.79,
        "JPY" => 148.0,
        "CNY" => 7.2,
        "CHF" => 0.88,
        "CAD" => 1.36,
        "AUD" => 1.52,
        "SGD" => 1.34,
        "HKD" => 7.82,
        "INR" => 83.0,
        "BRL" => 4.95,
        "MXN" => 17.1,
        "ZAR" => 18.7,
        "AED" => 3.67,
        "SAR" => 3.75,
        "SEK" => 10.6,
        "NOK" => 10.8,
        "PLN" => 4.0,
        "TRY" => 27.0,
        "KRW" => 1320.0,
        "NZD" => 1.63,
        "DKK" => 6.86,
        "ILS" => 3.7,
        _ => 1.0,
    }
}
