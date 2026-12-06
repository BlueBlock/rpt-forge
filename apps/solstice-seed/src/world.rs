//! Generation state and orchestration for Solstice Energy & Grid Systems.
//!
//! A single [`World`] threads one deterministic ChaCha8 RNG stream through all
//! 39 tables in FK-safe emit order.

use crate::calendar::ymd;
use crate::png::solid_png;
use crate::pools;
use crate::rng::Rng;
use crate::sql::{col, fk, fk_nul, fk_text, Table, Ty, Val};
use std::collections::BTreeMap;

/// Fixed PRNG seed (`"SOLSTICE"` in ASCII).
pub(crate) const SEED: u64 = 0x53_4f_4c_53_54_49_43_45;

/// Requested corpus size tier.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Tier {
    /// Committed CI tier (`telemetry_event` ~10k rows).
    Small,
    /// On-demand performance tier (`telemetry_event` ~1M rows).
    Large,
}

impl Tier {
    /// Parse `--tier`.
    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s {
            "small" => Some(Self::Small),
            "large" => Some(Self::Large),
            _ => None,
        }
    }

    fn factor(self) -> usize {
        match self {
            Tier::Small => 1,
            Tier::Large => 100,
        }
    }
}

/// Resolved per-table target counts for a tier.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sizing {
    pub(crate) sites: usize,
    pub(crate) contractors: usize,
    pub(crate) service_units: usize,
    pub(crate) suppliers: usize,
    pub(crate) products: usize,
    pub(crate) employees: usize,
    pub(crate) customers: usize,
    pub(crate) orders: usize,
    pub(crate) work_orders: usize,
}

impl Sizing {
    pub(crate) fn for_tier(tier: Tier) -> Self {
        let f = tier.factor();
        Self {
            sites: 120 * f,
            contractors: 40 * f,
            service_units: 200 * f,
            suppliers: 120 * f,
            products: 800 * f,
            employees: 200 * f,
            customers: 400 * f,
            orders: 1500 * f,
            work_orders: 1000 * f,
        }
    }
}

// --- compact FK index records -----------------------------------------------

#[derive(Debug, Clone, Copy)]
pub(crate) struct CountryIx {
    pub(crate) id: i64,
    pub(crate) region_id: i64,
    pub(crate) ccy: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CityIx {
    pub(crate) id: i64,
    pub(crate) region_id: i64,
    pub(crate) ccy: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct SiteIx {
    pub(crate) id: i64,
    pub(crate) city_id: i64,
    pub(crate) region_id: i64,
    pub(crate) source_id: i64,
    pub(crate) capacity_mw: f64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ContractorIx {
    pub(crate) id: i64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ProductIx {
    pub(crate) id: i64,
    pub(crate) price_cents: i64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CustomerIx {
    pub(crate) id: i64,
    pub(crate) city_id: i64,
    pub(crate) ccy: &'static str,
    pub(crate) account_rep_id: i64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct OrderIx {
    pub(crate) id: i64,
    pub(crate) customer_id: i64,
    pub(crate) ccy: &'static str,
    pub(crate) order_day: i32,
    pub(crate) status_id: i64,
    pub(crate) total_cents: i64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct OrderLineIx {
    pub(crate) id: i64,
    pub(crate) amount_cents: i64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct InvoiceIx {
    pub(crate) id: i64,
    pub(crate) ccy: &'static str,
    pub(crate) gross_cents: i64,
    pub(crate) invoice_day: i32,
    pub(crate) status_id: i64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct WorkOrderIx {
    pub(crate) id: i64,
    pub(crate) contractor_id: i64,
    pub(crate) dispatch_site: i64,
    pub(crate) target_site: i64,
    pub(crate) ccy: &'static str,
    pub(crate) dispatch_day: i32,
    pub(crate) end_day: i32,
    pub(crate) restored: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StageIx {
    pub(crate) id: i64,
    pub(crate) from_site: i64,
    pub(crate) to_site: i64,
    pub(crate) end_day: i32,
}

/// Complete generation state.
#[derive(Debug)]
pub(crate) struct World {
    pub(crate) rng: Rng,
    pub(crate) sizing: Sizing,
    pub(crate) blobs: BTreeMap<&'static str, Vec<u8>>,

    pub(crate) currencies: Vec<&'static str>,
    pub(crate) countries: Vec<CountryIx>,
    pub(crate) cities: Vec<CityIx>,
    pub(crate) cities_by_region: BTreeMap<i64, Vec<CityIx>>,
    pub(crate) leaf_categories: Vec<i64>,
    pub(crate) uoms: Vec<i64>,

    pub(crate) sites: Vec<SiteIx>,
    pub(crate) contractors: Vec<ContractorIx>,
    pub(crate) units_by_contractor: BTreeMap<i64, Vec<i64>>,
    pub(crate) suppliers: Vec<i64>,
    pub(crate) products: Vec<ProductIx>,
    pub(crate) departments: Vec<i64>,
    pub(crate) account_reps: Vec<i64>,
    pub(crate) project_managers: Vec<i64>,
    pub(crate) customers: Vec<CustomerIx>,
    pub(crate) customer_cum: Vec<f64>,

    pub(crate) orders: Vec<OrderIx>,
    pub(crate) order_lines_by_order: BTreeMap<i64, Vec<OrderLineIx>>,
    pub(crate) invoices: Vec<InvoiceIx>,
    pub(crate) work_orders: Vec<WorkOrderIx>,
    pub(crate) stages_by_work_order: BTreeMap<i64, Vec<StageIx>>,

    pub(crate) pending_provinces: Vec<(i64, i64)>,
}

impl World {
    /// Build all 39 tables for a tier in FK-safe emit order.
    pub(crate) fn build(tier: Tier) -> Vec<Table> {
        let mut blobs = BTreeMap::new();
        for (kind, color) in pools::BLOB_COLORS {
            blobs.insert(*kind, solid_png(4, *color));
        }
        let mut w = World {
            rng: Rng::from_seed(SEED),
            sizing: Sizing::for_tier(tier),
            blobs,
            currencies: Vec::new(),
            countries: Vec::new(),
            cities: Vec::new(),
            cities_by_region: BTreeMap::new(),
            leaf_categories: Vec::new(),
            uoms: Vec::new(),
            sites: Vec::new(),
            contractors: Vec::new(),
            units_by_contractor: BTreeMap::new(),
            suppliers: Vec::new(),
            products: Vec::new(),
            departments: Vec::new(),
            account_reps: Vec::new(),
            project_managers: Vec::new(),
            customers: Vec::new(),
            customer_cum: Vec::new(),
            orders: Vec::new(),
            order_lines_by_order: BTreeMap::new(),
            invoices: Vec::new(),
            work_orders: Vec::new(),
            stages_by_work_order: BTreeMap::new(),
            pending_provinces: Vec::new(),
        };

        // 1. Reference lookups & 2. Master entities.
        let mut tables = vec![
            w.gen_region(),
            w.gen_currency(),
            w.gen_country(),
            w.gen_state_province(),
            w.gen_city(),
            w.gen_industry(),
            w.gen_product_category(),
            w.gen_unit_of_measure(),
            w.gen_warranty_term(),
            w.gen_energy_source(),
            w.gen_sla_tier(),
            w.gen_status_table("order_status", pools::ORDER_STATUSES),
            w.gen_status_table("work_order_status", pools::WORK_ORDER_STATUSES),
            w.gen_status_table("payment_status", pools::PAYMENT_STATUSES),
            w.gen_commodity_index(),
            w.gen_charge_type(),
            w.gen_department(),
            w.gen_employee(),
            w.gen_site(),
            w.gen_contractor(),
            w.gen_service_unit(),
            w.gen_supplier(),
            w.gen_product(),
            w.gen_customer(),
            w.gen_customer_contact(),
        ];

        // 3. Fact / transactional tables.
        let (sales_order, order_line) = w.gen_orders();
        tables.push(sales_order);
        tables.push(order_line);
        let (invoice, invoice_line) = w.gen_invoices();
        tables.push(invoice);
        tables.push(invoice_line);
        tables.push(w.gen_payment());
        tables.push(w.gen_work_order());
        tables.push(w.gen_job_stage());
        tables.push(w.gen_telemetry_event());
        tables.push(w.gen_operating_charge());

        // 4. Market, projects & KPI tables.
        tables.push(w.gen_market_price());
        tables.push(w.gen_exchange_rate());
        let (project, project_task) = w.gen_projects();
        tables.push(project);
        tables.push(project_task);
        tables.push(w.gen_contractor_scorecard());

        tables
    }

    // --- shared value helpers -----------------------------------------------

    pub(crate) fn money_skewed(&mut self, median: f64, sigma: f64) -> i64 {
        (self.rng.lognormal(median, sigma).max(0.01) * 100.0).round() as i64
    }

    pub(crate) fn dec_skewed(&mut self, median: f64, sigma: f64, scale: u8) -> Val {
        let mul = 10f64.powi(i32::from(scale));
        Val::Dec(
            (self.rng.lognormal(median, sigma).max(0.0) * mul).round() as i64,
            scale,
        )
    }

    pub(crate) fn dec_normal(&mut self, mean: f64, sd: f64, lo: f64, hi: f64, scale: u8) -> Val {
        let mul = 10f64.powi(i32::from(scale));
        Val::Dec(
            (self.rng.bounded_normal(mean, sd, lo, hi) * mul).round() as i64,
            scale,
        )
    }

    pub(crate) fn dec(&mut self, lo: f64, hi: f64, scale: u8) -> Val {
        let mul = 10f64.powi(i32::from(scale));
        Val::Dec((self.rng.real(lo, hi) * mul).round() as i64, scale)
    }

    pub(crate) fn secs(&mut self) -> u32 {
        self.rng.int(0, 86_399) as u32
    }

    pub(crate) fn person(&mut self) -> (&'static str, &'static str) {
        (
            *self.rng.pick(pools::FIRST_NAMES),
            *self.rng.pick(pools::LAST_NAMES),
        )
    }

    pub(crate) fn blob(&self, kind: &str) -> Val {
        Val::Blob(self.blobs[kind].clone())
    }

    pub(crate) fn weighted_city(&mut self) -> CityIx {
        // NAM, EUR, APAC, LATAM, MEA.
        const REGION_WEIGHTS: [u32; 5] = [34, 28, 22, 8, 8];
        let region = self.rng.weighted(&REGION_WEIGHTS) as i64 + 1;
        match self.cities_by_region.get(&region) {
            Some(cs) if !cs.is_empty() => *self.rng.pick(&cs.clone()),
            _ => *self.rng.pick(&self.cities.clone()),
        }
    }

    pub(crate) fn weighted_customer(&mut self) -> CustomerIx {
        let total = self.customer_cum.last().copied().unwrap_or(0.0);
        if total <= 0.0 {
            return *self.rng.pick(&self.customers.clone());
        }
        let r = self.rng.real(0.0, total);
        let idx = self.customer_cum.partition_point(|&c| c < r);
        self.customers[idx.min(self.customers.len() - 1)]
    }

    /// An order/dispatch date weighted toward Q4 (seasonal surge).
    pub(crate) fn business_day(&mut self) -> i32 {
        const MONTH_WEIGHT: [u32; 12] = [6, 6, 8, 8, 9, 9, 10, 10, 9, 13, 15, 14];
        let year = 2021 + self.rng.int(0, 2) as i32;
        let total: u32 = MONTH_WEIGHT.iter().sum();
        let mut pick = self.rng.int(0, i64::from(total) - 1) as u32;
        let mut month = 1u32;
        for (i, wt) in MONTH_WEIGHT.iter().enumerate() {
            if pick < *wt {
                month = i as u32 + 1;
                break;
            }
            pick -= *wt;
        }
        let day = self.rng.int(1, 28) as u32;
        ymd(year, month, day)
    }

    // --- 1. reference table generators --------------------------------------

    fn gen_region(&mut self) -> Table {
        let mut t = Table::new(
            "region",
            vec![
                col("region_id", Ty::Int),
                col("code", Ty::Varchar(8)),
                col("name", Ty::Varchar(64)),
            ],
        );
        for (i, (code, name)) in pools::REGIONS.iter().enumerate() {
            t.push(vec![
                Val::Int(i as i64 + 1),
                Val::Text((*code).into()),
                Val::Text((*name).into()),
            ]);
        }
        t
    }

    fn gen_currency(&mut self) -> Table {
        let mut t = Table::new(
            "currency",
            vec![
                col("currency_code", Ty::Varchar(3)),
                col("name", Ty::Varchar(48)),
                col("symbol", Ty::Varchar(8)),
                col("decimal_places", Ty::Int),
            ],
        );
        for (code, name, symbol, dp) in pools::CURRENCIES {
            self.currencies.push(code);
            t.push(vec![
                Val::Text((*code).into()),
                Val::Text((*name).into()),
                Val::Text((*symbol).into()),
                Val::Int(i64::from(*dp)),
            ]);
        }
        t
    }

    fn gen_country(&mut self) -> Table {
        let mut t = Table::new(
            "country",
            vec![
                col("country_id", Ty::Int),
                fk("region_id", "region", "region_id"),
                col("iso2", Ty::Varchar(2)),
                col("iso3", Ty::Varchar(3)),
                col("name", Ty::Varchar(80)),
                fk_text("currency_code", "currency", "currency_code", 3),
            ],
        );
        let region_id = |code: &str| {
            pools::REGIONS
                .iter()
                .position(|(c, _)| *c == code)
                .map(|i| i as i64 + 1)
                .unwrap_or(1)
        };
        for (i, (iso2, iso3, name, region, ccy)) in pools::COUNTRIES.iter().enumerate() {
            let rid = region_id(region);
            self.countries.push(CountryIx {
                id: i as i64 + 1,
                region_id: rid,
                ccy,
            });
            t.push(vec![
                Val::Int(i as i64 + 1),
                Val::Int(rid),
                Val::Text((*iso2).into()),
                Val::Text((*iso3).into()),
                Val::Text((*name).into()),
                Val::Text((*ccy).into()),
            ]);
        }
        t
    }

    fn gen_state_province(&mut self) -> Table {
        let mut t = Table::new(
            "state_province",
            vec![
                col("province_id", Ty::Int),
                fk("country_id", "country", "country_id"),
                col("code", Ty::Varchar(8)),
                col("name", Ty::Varchar(80)),
            ],
        );
        let mut pid = 0i64;
        let countries = self.countries.clone();
        for c in &countries {
            let n = self.rng.int(4, 7);
            for _ in 0..n {
                pid += 1;
                let adj = *self.rng.pick(pools::PROVINCE_ADJ);
                let noun = *self.rng.pick(pools::PROVINCE_NOUN);
                let code = format!("SP{pid:03}");
                self.pending_provinces.push((pid, c.id));
                t.push(vec![
                    Val::Int(pid),
                    Val::Int(c.id),
                    Val::Text(code),
                    Val::Text(format!("{adj} {noun}")),
                ]);
            }
        }
        t
    }

    fn gen_city(&mut self) -> Table {
        let mut t = Table::new(
            "city",
            vec![
                col("city_id", Ty::Int),
                fk("province_id", "state_province", "province_id"),
                col("name", Ty::Varchar(80)),
                col("latitude", Ty::Numeric(9, 6)),
                col("longitude", Ty::Numeric(9, 6)),
                col("population", Ty::Int),
            ],
        );
        let mut cid = 0i64;
        let provinces = std::mem::take(&mut self.pending_provinces);
        for (province_id, country_id) in provinces {
            let region_id = self
                .countries
                .iter()
                .find(|c| c.id == country_id)
                .map(|c| c.region_id)
                .unwrap_or(1);
            let ccy = self
                .countries
                .iter()
                .find(|c| c.id == country_id)
                .map(|c| c.ccy)
                .unwrap_or("USD");
            let (clat, clon) = region_center(region_id);
            let n = self.rng.int(3, 7);
            for _ in 0..n {
                cid += 1;
                let head = *self.rng.pick(pools::CITY_HEADS);
                let body = *self.rng.pick(pools::CITY_BODIES);
                let lat = self.dec(clat - 6.0, clat + 6.0, 6);
                let lon = self.dec(clon - 8.0, clon + 8.0, 6);
                let pop = self.rng.int(15_000, 4_000_000);
                let city = CityIx {
                    id: cid,
                    region_id,
                    ccy,
                };
                self.cities.push(city);
                self.cities_by_region
                    .entry(region_id)
                    .or_default()
                    .push(city);
                t.push(vec![
                    Val::Int(cid),
                    Val::Int(province_id),
                    Val::Text(format!("{head}{body}")),
                    lat,
                    lon,
                    Val::Int(pop),
                ]);
            }
        }
        t
    }

    fn gen_industry(&mut self) -> Table {
        let mut t = Table::new(
            "industry",
            vec![col("industry_id", Ty::Int), col("name", Ty::Varchar(64))],
        );
        for (i, name) in pools::INDUSTRIES.iter().enumerate() {
            t.push(vec![Val::Int(i as i64 + 1), Val::Text((*name).into())]);
        }
        t
    }

    fn gen_product_category(&mut self) -> Table {
        let mut t = Table::new(
            "product_category",
            vec![
                col("category_id", Ty::Int),
                fk_nul("parent_id", "product_category", "category_id"),
                col("name", Ty::Varchar(80)),
                col("depth", Ty::Int),
            ],
        );
        let mut id = 0i64;
        let mut division_ids = Vec::new();
        for name in pools::CATEGORY_DIVISIONS {
            id += 1;
            division_ids.push(id);
            t.push(vec![
                Val::Int(id),
                Val::Null,
                Val::Text((*name).into()),
                Val::Int(1),
            ]);
        }
        let mut family_ids = Vec::new();
        for &div in &division_ids {
            let n = self.rng.int(2, 3);
            for _ in 0..n {
                id += 1;
                family_ids.push(id);
                let fam = *self.rng.pick(pools::CATEGORY_FAMILIES);
                t.push(vec![
                    Val::Int(id),
                    Val::Int(div),
                    Val::Text(fam.into()),
                    Val::Int(2),
                ]);
            }
        }
        for &fam in &family_ids {
            let n = self.rng.int(1, 3);
            for _ in 0..n {
                id += 1;
                self.leaf_categories.push(id);
                let q = *self.rng.pick(pools::PRODUCT_QUALIFIERS);
                let noun = *self.rng.pick(pools::PRODUCT_NOUNS);
                t.push(vec![
                    Val::Int(id),
                    Val::Int(fam),
                    Val::Text(format!("{q} {noun} Series")),
                    Val::Int(3),
                ]);
            }
        }
        t
    }

    fn gen_unit_of_measure(&mut self) -> Table {
        let mut t = Table::new(
            "unit_of_measure",
            vec![
                col("uom_id", Ty::Int),
                col("code", Ty::Varchar(8)),
                col("name", Ty::Varchar(32)),
            ],
        );
        for (i, (code, name)) in pools::UNITS.iter().enumerate() {
            self.uoms.push(i as i64 + 1);
            t.push(vec![
                Val::Int(i as i64 + 1),
                Val::Text((*code).into()),
                Val::Text((*name).into()),
            ]);
        }
        t
    }

    fn gen_warranty_term(&mut self) -> Table {
        let mut t = Table::new(
            "warranty_term",
            vec![
                col("warranty_id", Ty::Int),
                col("code", Ty::Varchar(8)),
                col("name", Ty::Varchar(48)),
            ],
        );
        for (i, (code, name)) in pools::WARRANTY_TERMS.iter().enumerate() {
            t.push(vec![
                Val::Int(i as i64 + 1),
                Val::Text((*code).into()),
                Val::Text((*name).into()),
            ]);
        }
        t
    }

    fn gen_energy_source(&mut self) -> Table {
        let mut t = Table::new(
            "energy_source",
            vec![
                col("source_id", Ty::Int),
                col("code", Ty::Varchar(8)),
                col("name", Ty::Varchar(32)),
            ],
        );
        for (i, (code, name)) in pools::ENERGY_SOURCES.iter().enumerate() {
            t.push(vec![
                Val::Int(i as i64 + 1),
                Val::Text((*code).into()),
                Val::Text((*name).into()),
            ]);
        }
        t
    }

    fn gen_sla_tier(&mut self) -> Table {
        let mut t = Table::new(
            "sla_tier",
            vec![
                col("tier_id", Ty::Int),
                col("code", Ty::Varchar(8)),
                col("name", Ty::Varchar(24)),
                col("target_restore_hours", Ty::Int),
            ],
        );
        for (i, (code, name, hours)) in pools::SLA_TIERS.iter().enumerate() {
            t.push(vec![
                Val::Int(i as i64 + 1),
                Val::Text((*code).into()),
                Val::Text((*name).into()),
                Val::Int(*hours),
            ]);
        }
        t
    }

    fn gen_status_table(&mut self, name: &'static str, rows: &[(&str, &str, i64)]) -> Table {
        let mut t = Table::new(
            name,
            vec![
                col("id", Ty::Int),
                col("code", Ty::Varchar(12)),
                col("name", Ty::Varchar(32)),
                col("sort_order", Ty::Int),
            ],
        );
        for (i, (code, label, sort)) in rows.iter().enumerate() {
            t.push(vec![
                Val::Int(i as i64 + 1),
                Val::Text((*code).into()),
                Val::Text((*label).into()),
                Val::Int(*sort),
            ]);
        }
        t
    }

    fn gen_commodity_index(&mut self) -> Table {
        let mut t = Table::new(
            "commodity_index",
            vec![
                col("index_id", Ty::Int),
                col("code", Ty::Varchar(12)),
                col("name", Ty::Varchar(48)),
            ],
        );
        for (i, (code, name)) in pools::COMMODITY_INDICES.iter().enumerate() {
            t.push(vec![
                Val::Int(i as i64 + 1),
                Val::Text((*code).into()),
                Val::Text((*name).into()),
            ]);
        }
        t
    }

    fn gen_charge_type(&mut self) -> Table {
        let mut t = Table::new(
            "charge_type",
            vec![
                col("charge_id", Ty::Int),
                col("code", Ty::Varchar(16)),
                col("name", Ty::Varchar(48)),
            ],
        );
        for (i, (code, name)) in pools::CHARGE_TYPES.iter().enumerate() {
            t.push(vec![
                Val::Int(i as i64 + 1),
                Val::Text((*code).into()),
                Val::Text((*name).into()),
            ]);
        }
        t
    }
}

fn region_center(region_id: i64) -> (f64, f64) {
    match region_id {
        1 => (39.7, -104.9), // NAM (Denver hub)
        2 => (50.1, 8.7),    // EUR
        3 => (22.3, 114.2),  // APAC
        4 => (-15.8, -47.9), // LATAM
        5 => (24.5, 54.4),   // MEA
        _ => (0.0, 0.0),
    }
}
