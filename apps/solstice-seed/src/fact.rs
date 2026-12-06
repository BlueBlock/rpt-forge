//! Transactional / fact-table generators for Solstice Energy & Grid Systems.

use crate::calendar::civil_from_days;
use crate::pools;
use crate::sql::{col, fk, fk_bigint, fk_nul, fk_text, nul, Table, Ty, Val};
use crate::world::{InvoiceIx, OrderIx, OrderLineIx, StageIx, WorkOrderIx, World};

// Order-status IDs (mirror pools::ORDER_STATUSES).
const OS_QUOTED: i64 = 1;
const OS_CANCELLED: i64 = 6;
// Payment-status IDs (mirror pools::PAYMENT_STATUSES).
const PS_OPEN: i64 = 1;
const PS_PART: i64 = 2;
const PS_PAID: i64 = 3;
const PS_OVERDUE: i64 = 4;
const PS_VOID: i64 = 5;
// Work-order-status IDs (mirror pools::WORK_ORDER_STATUSES).
const WOS_RESTORED: i64 = 5;

impl World {
    fn order_status(&mut self) -> i64 {
        let r = self.rng.real(0.0, 1.0);
        match r {
            x if x < 0.08 => OS_QUOTED,
            x if x < 0.24 => 2, // Approved
            x if x < 0.40 => 3, // Factory Staging
            x if x < 0.62 => 4, // Shipped
            x if x < 0.94 => 5, // Delivered
            _ => OS_CANCELLED,
        }
    }

    pub(crate) fn gen_orders(&mut self) -> (Table, Table) {
        let mut orders = Table::new(
            "sales_order",
            vec![
                col("order_id", Ty::Int),
                fk("customer_id", "customer", "customer_id"),
                col("order_date", Ty::Date),
                col("required_date", Ty::Date),
                fk("status_id", "order_status", "id"),
                fk_text("currency_code", "currency", "currency_code", 3),
                fk("account_rep_id", "employee", "employee_id"),
                fk("ship_to_city_id", "city", "city_id"),
                fk("warranty_id", "warranty_term", "warranty_id"),
                col("total_amount", Ty::Numeric(14, 2)),
            ],
        );
        let mut lines = Table::new(
            "order_line",
            vec![
                col("order_line_id", Ty::BigInt),
                fk("order_id", "sales_order", "order_id"),
                fk("product_id", "product", "product_id"),
                col("quantity", Ty::Int),
                col("unit_price", Ty::Numeric(12, 2)),
                col("discount_pct", Ty::Numeric(5, 2)),
                col("line_amount", Ty::Numeric(14, 2)),
            ],
        );

        let warranties = pools::WARRANTY_TERMS.len() as i64;
        let mut line_id = 0i64;
        for i in 0..self.sizing.orders {
            let id = i as i64 + 1;
            let customer = self.weighted_customer();
            let order_day = self.business_day();
            let required = order_day + self.rng.int(10, 60) as i32;
            let status = self.order_status();
            let ship_city = if self.rng.chance(0.72) {
                customer.city_id
            } else {
                self.weighted_city().id
            };
            let warranty = self.rng.int(1, warranties);

            let n = 1 + self.rng.poisson(2.3);
            let mut total = 0i64;
            let mut line_ix = Vec::new();
            for _ in 0..n {
                line_id += 1;
                let product = *self.rng.pick(&self.products.clone());
                let qty = 1 + self.rng.poisson(6.0);
                let unit = product.price_cents;
                let disc_bp = if self.rng.chance(0.38) {
                    self.rng.int(0, 2000) // up to 20.00%
                } else {
                    0
                };
                let disc_frac = disc_bp as f64 / 10_000.0;
                let amount = ((qty * unit) as f64 * (1.0 - disc_frac)).round() as i64;
                total += amount;
                line_ix.push(OrderLineIx {
                    id: line_id,
                    amount_cents: amount,
                });
                lines.push(vec![
                    Val::Int(line_id),
                    Val::Int(id),
                    Val::Int(product.id),
                    Val::Int(qty),
                    Val::Dec(unit, 2),
                    Val::Dec(disc_bp, 2),
                    Val::Dec(amount, 2),
                ]);
            }
            self.order_lines_by_order.insert(id, line_ix);
            self.orders.push(OrderIx {
                id,
                customer_id: customer.id,
                ccy: customer.ccy,
                order_day,
                status_id: status,
                total_cents: total,
            });
            orders.push(vec![
                Val::Int(id),
                Val::Int(customer.id),
                Val::Date(order_day),
                Val::Date(required),
                Val::Int(status),
                Val::Text(customer.ccy.into()),
                Val::Int(customer.account_rep_id),
                Val::Int(ship_city),
                Val::Int(warranty),
                Val::Dec(total, 2),
            ]);
        }
        (orders, lines)
    }

    fn payment_status(&mut self) -> i64 {
        let r = self.rng.real(0.0, 1.0);
        match r {
            x if x < 0.48 => PS_PAID,
            x if x < 0.67 => PS_PART,
            x if x < 0.85 => PS_OPEN,
            x if x < 0.97 => PS_OVERDUE,
            _ => PS_VOID,
        }
    }

    pub(crate) fn gen_invoices(&mut self) -> (Table, Table) {
        let mut invoices = Table::new(
            "invoice",
            vec![
                col("invoice_id", Ty::Int),
                fk("order_id", "sales_order", "order_id"),
                fk("customer_id", "customer", "customer_id"),
                col("invoice_date", Ty::Date),
                col("due_date", Ty::Date),
                fk_text("currency_code", "currency", "currency_code", 3),
                col("amount_net", Ty::Numeric(14, 2)),
                col("tax_amount", Ty::Numeric(14, 2)),
                col("amount_gross", Ty::Numeric(14, 2)),
                fk("status_id", "payment_status", "id"),
            ],
        );
        let mut inv_lines = Table::new(
            "invoice_line",
            vec![
                col("invoice_line_id", Ty::BigInt),
                fk("invoice_id", "invoice", "invoice_id"),
                fk_bigint("order_line_id", "order_line", "order_line_id"),
                col("amount", Ty::Numeric(14, 2)),
            ],
        );
        const TAX_RATES: [i64; 5] = [0, 5_000, 8_250, 15_000, 20_000];

        let mut inv_id = 0i64;
        let mut inv_line_id = 0i64;
        for o in self.orders.clone() {
            if o.status_id == OS_QUOTED || o.status_id == OS_CANCELLED {
                continue;
            }
            inv_id += 1;
            let invoice_day = o.order_day + self.rng.int(1, 10) as i32;
            let due = invoice_day + self.rng.int(15, 60) as i32;
            let status = self.payment_status();
            // Void / credit-memo rows carry negative currency amounts so negative
            // formatting `($305.00)` and Alert Crimson conditional styles render naturally.
            let sign = if status == PS_VOID { -1 } else { 1 };
            let net = o.total_cents * sign;
            let rate = *self.rng.pick(&TAX_RATES);
            let tax = (net as f64 * rate as f64 / 100_000.0).round() as i64;
            let gross = net + tax;
            self.invoices.push(InvoiceIx {
                id: inv_id,
                ccy: o.ccy,
                gross_cents: gross,
                invoice_day,
                status_id: status,
            });
            invoices.push(vec![
                Val::Int(inv_id),
                Val::Int(o.id),
                Val::Int(o.customer_id),
                Val::Date(invoice_day),
                Val::Date(due),
                Val::Text(o.ccy.into()),
                Val::Dec(net, 2),
                Val::Dec(tax, 2),
                Val::Dec(gross, 2),
                Val::Int(status),
            ]);
            if let Some(order_lines) = self.order_lines_by_order.get(&o.id).cloned() {
                let take = self.rng.int(1, 2).min(order_lines.len() as i64) as usize;
                for ol in order_lines.into_iter().take(take) {
                    inv_line_id += 1;
                    inv_lines.push(vec![
                        Val::Int(inv_line_id),
                        Val::Int(inv_id),
                        Val::Int(ol.id),
                        Val::Dec(ol.amount_cents * sign, 2),
                    ]);
                }
            }
        }
        (invoices, inv_lines)
    }

    pub(crate) fn gen_payment(&mut self) -> Table {
        let mut t = Table::new(
            "payment",
            vec![
                col("payment_id", Ty::Int),
                fk("invoice_id", "invoice", "invoice_id"),
                col("payment_date", Ty::Date),
                col("amount", Ty::Numeric(14, 2)),
                col("method", Ty::Varchar(16)),
                fk_text("currency_code", "currency", "currency_code", 3),
            ],
        );
        let mut pid = 0i64;
        for inv in self.invoices.clone() {
            let installments: i64 = match inv.status_id {
                PS_PAID => 1 + i64::from(self.rng.chance(0.3)),
                PS_PART => 1,
                PS_OVERDUE => i64::from(self.rng.chance(0.4)),
                _ => 0,
            };
            if installments == 0 || inv.gross_cents <= 0 {
                continue;
            }
            let paid_total = if inv.status_id == PS_PAID {
                inv.gross_cents
            } else {
                (inv.gross_cents as f64 * self.rng.real(0.2, 0.7)).round() as i64
            };
            let mut remaining = paid_total;
            for k in 0..installments {
                pid += 1;
                let amount = if k + 1 == installments {
                    remaining
                } else {
                    let part = (paid_total as f64 * 0.5).round() as i64;
                    remaining -= part;
                    part
                };
                let day = inv.invoice_day + self.rng.int(5, 90) as i32;
                let method = *self.rng.pick(pools::PAYMENT_METHODS);
                t.push(vec![
                    Val::Int(pid),
                    Val::Int(inv.id),
                    Val::Date(day),
                    Val::Dec(amount, 2),
                    Val::Text(method.into()),
                    Val::Text(inv.ccy.into()),
                ]);
            }
        }
        t
    }

    fn work_order_status(&mut self) -> i64 {
        let r = self.rng.real(0.0, 1.0);
        match r {
            x if x < 0.06 => 1, // Logged
            x if x < 0.14 => 2, // Dispatched
            x if x < 0.26 => 3, // On-Site
            x if x < 0.34 => 4, // Sync & Testing
            x if x < 0.92 => WOS_RESTORED,
            _ => 6, // Escalated
        }
    }

    pub(crate) fn gen_work_order(&mut self) -> Table {
        let mut t = Table::new(
            "work_order",
            vec![
                col("work_order_id", Ty::Int),
                fk_nul("order_id", "sales_order", "order_id"),
                fk("contractor_id", "contractor", "contractor_id"),
                fk("dispatch_site_id", "site", "site_id"),
                fk("target_site_id", "site", "site_id"),
                fk("source_id", "energy_source", "source_id"),
                fk("sla_tier_id", "sla_tier", "tier_id"),
                fk("status_id", "work_order_status", "id"),
                col("logged_date", Ty::Date),
                col("planned_dispatch", Ty::Date),
                col("actual_dispatch", Ty::Date),
                col("planned_restore", Ty::Date),
                nul("actual_restore", Ty::Date),
                col("affected_mw", Ty::Numeric(10, 2)),
                col("energy_lost_mwh", Ty::Numeric(12, 2)),
                col("repair_cost", Ty::Numeric(14, 2)),
                fk_text("currency_code", "currency", "currency_code", 3),
                col("crew_hours", Ty::Numeric(10, 2)),
            ],
        );
        let tiers = pools::SLA_TIERS;
        for i in 0..self.sizing.work_orders {
            let id = i as i64 + 1;
            let order = *self.rng.pick(&self.orders.clone());
            let linked_order = if self.rng.chance(0.75) {
                Val::Int(order.id)
            } else {
                Val::Null
            };
            let contractor = *self.rng.pick(&self.contractors.clone());
            let dispatch_site = *self.rng.pick(&self.sites.clone());
            let mut target_site = *self.rng.pick(&self.sites.clone());
            if target_site.id == dispatch_site.id && self.sites.len() > 1 {
                target_site = *self.rng.pick(&self.sites.clone());
            }
            let tier_idx = self.rng.weighted(&[20, 45, 25, 10]);
            let target_days = ((tiers[tier_idx].2 + 23) / 24).max(1) as i32;
            let status = self.work_order_status();

            let logged = order.order_day + self.rng.int(0, 6) as i32;
            let planned_dispatch = logged + self.rng.int(1, 4) as i32;
            let actual_dispatch = planned_dispatch + self.rng.int(-1, 3) as i32;
            let planned_restore = actual_dispatch + target_days;

            // Right-skewed restoration duration (log-normal around target_days).
            let actual_restore_day = if status == WOS_RESTORED {
                let dur = self
                    .rng
                    .lognormal(target_days as f64 * 1.4, 0.55)
                    .round()
                    .max(1.0) as i32;
                Some(actual_dispatch + dur)
            } else if self.rng.chance(0.25) {
                let dur = self
                    .rng
                    .lognormal(target_days as f64 * 1.6, 0.6)
                    .round()
                    .max(1.0) as i32;
                Some(actual_dispatch + dur)
            } else {
                None
            };
            let end_day = actual_restore_day.unwrap_or(planned_restore);
            let actual_restore_val = actual_restore_day.map(Val::Date).unwrap_or(Val::Null);

            let affected_mw = self
                .rng
                .lognormal(target_site.capacity_mw * 0.25, 0.75)
                .clamp(1.0, target_site.capacity_mw);
            let duration_h = ((end_day - actual_dispatch).max(1) as f64) * 24.0;
            let lost_mwh = affected_mw * duration_h * self.rng.real(0.18, 0.45);
            let repair_cost = self.money_skewed(4_800.0, 0.85);
            let crew_hours = self.dec_skewed(28.0, 0.8, 2);

            self.work_orders.push(WorkOrderIx {
                id,
                contractor_id: contractor.id,
                dispatch_site: dispatch_site.id,
                target_site: target_site.id,
                ccy: order.ccy,
                dispatch_day: actual_dispatch,
                end_day,
                restored: actual_restore_day.is_some(),
            });
            t.push(vec![
                Val::Int(id),
                linked_order,
                Val::Int(contractor.id),
                Val::Int(dispatch_site.id),
                Val::Int(target_site.id),
                Val::Int(target_site.source_id),
                Val::Int(tier_idx as i64 + 1),
                Val::Int(status),
                Val::Date(logged),
                Val::Date(planned_dispatch),
                Val::Date(actual_dispatch),
                Val::Date(planned_restore),
                actual_restore_val,
                Val::Dec((affected_mw * 100.0).round() as i64, 2),
                Val::Dec((lost_mwh * 100.0).round() as i64, 2),
                Val::Dec(repair_cost, 2),
                Val::Text(order.ccy.into()),
                crew_hours,
            ]);
        }
        t
    }

    pub(crate) fn gen_job_stage(&mut self) -> Table {
        let mut t = Table::new(
            "job_stage",
            vec![
                col("stage_id", Ty::BigInt),
                fk("work_order_id", "work_order", "work_order_id"),
                col("sequence", Ty::Int),
                fk("from_site_id", "site", "site_id"),
                fk("to_site_id", "site", "site_id"),
                fk("source_id", "energy_source", "source_id"),
                fk("contractor_id", "contractor", "contractor_id"),
                fk("unit_id", "service_unit", "unit_id"),
                col("planned_start", Ty::Date),
                col("actual_start", Ty::Date),
                col("planned_end", Ty::Date),
                col("actual_end", Ty::Date),
                col("travel_km", Ty::Numeric(10, 2)),
                col("stage_cost", Ty::Numeric(14, 2)),
            ],
        );
        let sources = pools::ENERGY_SOURCES.len() as i64;
        let mut stage_id = 0i64;
        for wo in self.work_orders.clone() {
            let n = 1 + self.rng.poisson(1.4);
            let span = (wo.end_day - wo.dispatch_day).max(0) as i64;
            let weights: Vec<i64> = (0..n).map(|_| self.rng.int(1, 10)).collect();
            let total: i64 = weights.iter().sum::<i64>().max(1);
            let mut acc = 0i64;
            let mut from = wo.dispatch_site;
            let mut start = wo.dispatch_day;
            let mut stages = Vec::new();
            for (i, w) in weights.iter().enumerate() {
                stage_id += 1;
                let seq = i as i64 + 1;
                acc += *w;
                let end = if seq == n {
                    wo.end_day
                } else {
                    wo.dispatch_day + (span * acc / total) as i32
                };
                let to = if seq == n {
                    wo.target_site
                } else {
                    self.rng.pick(&self.sites.clone()).id
                };
                let source = self.rng.int(1, sources);
                let unit = self.pick_service_unit(wo.contractor_id);
                let planned_end = (end - self.rng.int(0, 2) as i32).max(start);
                let travel = self.dec_skewed(140.0, 0.85, 2);
                let cost = self.money_skewed(2_100.0, 0.8);
                stages.push(StageIx {
                    id: stage_id,
                    from_site: from,
                    to_site: to,
                    end_day: end,
                });
                t.push(vec![
                    Val::Int(stage_id),
                    Val::Int(wo.id),
                    Val::Int(seq),
                    Val::Int(from),
                    Val::Int(to),
                    Val::Int(source),
                    Val::Int(wo.contractor_id),
                    Val::Int(unit),
                    Val::Date(start),
                    Val::Date(start),
                    Val::Date(planned_end),
                    Val::Date(end),
                    travel,
                    Val::Dec(cost, 2),
                ]);
                from = to;
                start = end;
            }
            self.stages_by_work_order.insert(wo.id, stages);
        }
        t
    }

    fn pick_service_unit(&mut self, contractor_id: i64) -> i64 {
        if let Some(u) = self.units_by_contractor.get(&contractor_id).cloned() {
            if !u.is_empty() {
                return *self.rng.pick(&u);
            }
        }
        self.rng.int(1, self.sizing.service_units as i64)
    }

    pub(crate) fn gen_telemetry_event(&mut self) -> Table {
        let mut t = Table::new(
            "telemetry_event",
            vec![
                col("event_id", Ty::BigInt),
                fk("work_order_id", "work_order", "work_order_id"),
                fk_bigint("stage_id", "job_stage", "stage_id"),
                col("event_time", Ty::Timestamp),
                col("event_type", Ty::Varchar(30)),
                fk("site_id", "site", "site_id"),
                fk("city_id", "city", "city_id"),
                col("output_mw", Ty::Numeric(10, 3)),
                nul("ambient_temp_c", Ty::Numeric(5, 2)),
                nul("notes", Ty::Varchar(200)),
            ],
        );
        let mut event_id = 0i64;
        for wo in self.work_orders.clone() {
            let stages = self
                .stages_by_work_order
                .get(&wo.id)
                .cloned()
                .unwrap_or_default();
            if stages.is_empty() {
                continue;
            }
            // ~10 events per work order -> ~10k small, ~1M large.
            let n = 3 + self.rng.poisson(7.0);
            let span = (wo.end_day - wo.dispatch_day).max(1) as i64;
            let intermediate = if wo.restored { n - 1 } else { n };
            let mut times: Vec<(i32, u32)> = Vec::with_capacity(n as usize);
            for _ in 0..intermediate {
                let day = wo.dispatch_day + self.rng.int(0, span - 1) as i32;
                times.push((day, self.secs()));
            }
            times.sort_unstable();
            if wo.restored {
                times.push((wo.end_day, 0));
            }
            for (idx, (day, secs)) in times.iter().copied().enumerate() {
                event_id += 1;
                let terminal = wo.restored && idx + 1 == times.len();
                let stage = stage_for_day(&stages, day);
                let etype = if terminal {
                    "RESTORED"
                } else {
                    *self.rng.pick(pools::TELEMETRY_EVENT_TYPES)
                };
                let site_id = if self.rng.chance(0.5) {
                    stage.from_site
                } else {
                    stage.to_site
                };
                let (city_id, cap_mw) = self.site_meta(site_id);
                let output_mw = self.dec(0.0, cap_mw, 3);
                // Nullable ambient temperature for IsNull / HasValue probes.
                let temp = if self.rng.chance(0.65) {
                    self.dec_normal(21.5, 11.0, -18.0, 48.0, 2)
                } else {
                    Val::Null
                };
                let notes = if self.rng.chance(0.30) {
                    Val::Text(format!(
                        "SCADA {etype} telemetry frame #{event_id}; grid frequency nominal at 60.00 Hz."
                    ))
                } else {
                    Val::Null
                };
                t.push(vec![
                    Val::Int(event_id),
                    Val::Int(wo.id),
                    Val::Int(stage.id),
                    Val::Ts(day, secs),
                    Val::Text(etype.into()),
                    Val::Int(site_id),
                    Val::Int(city_id),
                    output_mw,
                    temp,
                    notes,
                ]);
            }
        }
        t
    }

    fn site_meta(&self, site_id: i64) -> (i64, f64) {
        self.sites
            .iter()
            .find(|s| s.id == site_id)
            .map(|s| (s.city_id, s.capacity_mw))
            .unwrap_or((1, 50.0))
    }

    pub(crate) fn gen_operating_charge(&mut self) -> Table {
        let mut t = Table::new(
            "operating_charge",
            vec![
                col("charge_id", Ty::BigInt),
                fk("work_order_id", "work_order", "work_order_id"),
                fk("charge_type_id", "charge_type", "charge_id"),
                col("amount", Ty::Numeric(14, 2)),
                fk_text("currency_code", "currency", "currency_code", 3),
            ],
        );
        let charge_types = pools::CHARGE_TYPES.len() as i64;
        let mut cid = 0i64;
        for wo in self.work_orders.clone() {
            let (_y, mo, _d) = civil_from_days(wo.dispatch_day);
            let summer_peak = matches!(mo, 7 | 8);
            // Always labor; usually parts; peak-dispatch during summer heatwave or priority calls.
            let mut kinds = vec![1i64]; // LABOR
            if self.rng.chance(0.75) {
                kinds.push(2); // PARTS
            }
            if summer_peak || self.rng.chance(0.45) {
                kinds.push(3); // PEAK_DISPATCH
            }
            let extra = self.rng.int(0, 1);
            for _ in 0..extra {
                kinds.push(self.rng.int(4, charge_types));
            }
            for kind in kinds {
                cid += 1;
                let base_median = if kind == 3 && summer_peak {
                    1_900.0
                } else {
                    750.0
                };
                let amount = self.money_skewed(base_median, 0.85);
                t.push(vec![
                    Val::Int(cid),
                    Val::Int(wo.id),
                    Val::Int(kind),
                    Val::Dec(amount, 2),
                    Val::Text(wo.ccy.into()),
                ]);
            }
        }
        t
    }
}

fn stage_for_day(stages: &[StageIx], day: i32) -> StageIx {
    stages
        .iter()
        .find(|st| day <= st.end_day)
        .copied()
        .unwrap_or_else(|| *stages.last().expect("work order has at least one stage"))
}
