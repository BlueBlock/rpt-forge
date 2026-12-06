//! Master-data generators for Solstice Energy & Grid Systems.

use crate::calendar::{last_day, ymd};
use crate::pools;
use crate::sql::{col, fk, fk_nul, fk_text, nul, Table, Ty, Val};
use crate::world::{ContractorIx, CustomerIx, ProductIx, SiteIx, World};

/// Fixed organization tree: `(name, parent_id_1_based_or_0)`.
const DEPARTMENTS: &[(&str, i64)] = &[
    ("Solstice Energy & Grid Systems", 0),
    ("Solstice Generation", 1),
    ("Solstice Hardware", 1),
    ("Solstice Capital Build", 1),
    ("Finance & Treasury", 1),
    ("People & Safety", 1),
    ("Grid Software & SCADA", 1),
    ("Solar & Storage Operations", 2),
    ("Wind & Hydro Operations", 2),
    ("Field Dispatch & Fleet", 2),
    ("Utility Account Sales", 3),
    ("Supply Chain & Sourcing", 3),
    ("Hardware Engineering", 3),
    ("Program & Site Delivery", 4),
    ("Billing & Collections", 5),
];

const DEPT_SALES: i64 = 11;
const DEPT_PROJECT: i64 = 14;

impl World {
    fn letters(&mut self, n: usize) -> String {
        (0..n)
            .map(|_| (b'A' + self.rng.int(0, 25) as u8) as char)
            .collect()
    }

    fn company(&mut self, heads: &[&'static str], tails: &[&'static str]) -> String {
        format!("{} {}", self.rng.pick(heads), self.rng.pick(tails))
    }

    fn any_country(&mut self) -> crate::world::CountryIx {
        *self.rng.pick(&self.countries.clone())
    }

    pub(crate) fn gen_department(&mut self) -> Table {
        let mut t = Table::new(
            "department",
            vec![
                col("department_id", Ty::Int),
                fk_nul("parent_id", "department", "department_id"),
                col("name", Ty::Varchar(64)),
            ],
        );
        for (i, (name, parent)) in DEPARTMENTS.iter().enumerate() {
            let id = i as i64 + 1;
            self.departments.push(id);
            t.push(vec![
                Val::Int(id),
                if *parent == 0 {
                    Val::Null
                } else {
                    Val::Int(*parent)
                },
                Val::Text((*name).into()),
            ]);
        }
        t
    }

    pub(crate) fn gen_employee(&mut self) -> Table {
        let mut t = Table::new(
            "employee",
            vec![
                col("employee_id", Ty::Int),
                fk("department_id", "department", "department_id"),
                fk_nul("manager_id", "employee", "employee_id"),
                col("first_name", Ty::Varchar(48)),
                col("last_name", Ty::Varchar(48)),
                col("title", Ty::Varchar(64)),
                col("hire_date", Ty::Date),
                col("salary", Ty::Numeric(12, 2)),
                fk_text("currency_code", "currency", "currency_code", 3),
                fk("region_id", "region", "region_id"),
                nul("photo", Ty::Blob),
                col("is_active", Ty::Bool),
            ],
        );
        for i in 0..self.sizing.employees {
            let id = i as i64 + 1;
            let (dept, title) = if self.rng.chance(0.30) {
                self.account_reps.push(id);
                (
                    DEPT_SALES,
                    if self.rng.chance(0.5) {
                        "Utility Account Director"
                    } else {
                        "Grid Hardware Account Rep"
                    },
                )
            } else if self.rng.chance(0.14) {
                self.project_managers.push(id);
                (DEPT_PROJECT, "Capital Program Manager")
            } else {
                (
                    *self.rng.pick(&self.departments.clone()),
                    *self.rng.pick(pools::TITLES),
                )
            };
            let country = self.any_country();
            let manager = if id > 1 && self.rng.chance(0.86) {
                Val::Int(self.rng.int(1, id - 1))
            } else {
                Val::Null
            };
            let (first, last) = self.person();
            let hire =
                self.rng
                    .int(ymd(2010, 1, 1) as i64, ymd(2020, 12, 31) as i64) as i32;
            let salary = self.dec(52_000.0, 210_000.0, 2);
            let photo = if self.rng.chance(0.82) {
                self.blob("employee")
            } else {
                Val::Null
            };
            t.push(vec![
                Val::Int(id),
                Val::Int(dept),
                manager,
                Val::Text(first.into()),
                Val::Text(last.into()),
                Val::Text(title.into()),
                Val::Date(hire),
                salary,
                Val::Text(country.ccy.into()),
                Val::Int(country.region_id),
                photo,
                Val::Bool(self.rng.chance(0.93)),
            ]);
        }
        if self.account_reps.is_empty() {
            self.account_reps.push(1);
        }
        if self.project_managers.is_empty() {
            self.project_managers.push(1);
        }
        t
    }

    pub(crate) fn gen_site(&mut self) -> Table {
        let mut t = Table::new(
            "site",
            vec![
                col("site_id", Ty::Int),
                fk("city_id", "city", "city_id"),
                fk("primary_source_id", "energy_source", "source_id"),
                col("site_type", Ty::Varchar(16)),
                col("code", Ty::Varchar(16)),
                col("name", Ty::Varchar(80)),
                col("capacity_mw", Ty::Numeric(10, 2)),
                col("commissioned_date", Ty::Date),
                nul("image", Ty::Blob),
            ],
        );
        // Solar > Wind > BESS > Hydro
        const SOURCE_WEIGHTS: [u32; 4] = [42, 28, 20, 10];
        for i in 0..self.sizing.sites {
            let id = i as i64 + 1;
            let city = self.weighted_city();
            let source_id = self.rng.weighted(&SOURCE_WEIGHTS) as i64 + 1;
            let site_type = match source_id {
                1 => {
                    if self.rng.chance(0.85) {
                        "SOLAR_PARK"
                    } else {
                        "SUBSTATION"
                    }
                }
                2 => "WIND_FARM",
                3 => "BESS_YARD",
                _ => "HYDRO_PLANT",
            };
            let head = *self.rng.pick(pools::COMPANY_HEADS);
            let cap_mw = self.rng.lognormal(75.0, 0.85).clamp(5.0, 850.0);
            let commissioned = self.rng.int(ymd(2008, 1, 1) as i64, last_day() as i64) as i32;
            let image = if self.rng.chance(0.75) {
                self.blob("site")
            } else {
                Val::Null
            };
            let pretty_type = match site_type {
                "SOLAR_PARK" => "Solar Park",
                "WIND_FARM" => "Wind Farm",
                "BESS_YARD" => "BESS Yard",
                "SUBSTATION" => "Grid Substation",
                _ => "Hydro Station",
            };
            self.sites.push(SiteIx {
                id,
                city_id: city.id,
                region_id: city.region_id,
                source_id,
                capacity_mw: cap_mw,
            });
            t.push(vec![
                Val::Int(id),
                Val::Int(city.id),
                Val::Int(source_id),
                Val::Text(site_type.into()),
                Val::Text(format!("SITE-{id:04}")),
                Val::Text(format!("{head} {pretty_type}")),
                Val::Dec((cap_mw * 100.0).round() as i64, 2),
                Val::Date(commissioned),
                image,
            ]);
        }
        t
    }

    pub(crate) fn gen_contractor(&mut self) -> Table {
        let mut t = Table::new(
            "contractor",
            vec![
                col("contractor_id", Ty::Int),
                col("name", Ty::Varchar(80)),
                fk("primary_source_id", "energy_source", "source_id"),
                col("vendor_code", Ty::Varchar(10)),
                col("is_internal_crew", Ty::Bool),
                nul("logo", Ty::Blob),
            ],
        );
        const SOURCE_WEIGHTS: [u32; 4] = [40, 28, 22, 10];
        for i in 0..self.sizing.contractors {
            let id = i as i64 + 1;
            let source_id = self.rng.weighted(&SOURCE_WEIGHTS) as i64 + 1;
            let internal = i == 0 || self.rng.chance(0.25);
            let name = self.company(pools::CONTRACTOR_HEADS, pools::CONTRACTOR_TAILS);
            let code = format!("{}{:02}", self.letters(3), id % 100);
            let logo = if self.rng.chance(0.80) {
                self.blob("contractor")
            } else {
                Val::Null
            };
            self.contractors.push(ContractorIx { id });
            t.push(vec![
                Val::Int(id),
                Val::Text(name),
                Val::Int(source_id),
                Val::Text(code),
                Val::Bool(internal),
                logo,
            ]);
        }
        t
    }

    pub(crate) fn gen_service_unit(&mut self) -> Table {
        let mut t = Table::new(
            "service_unit",
            vec![
                col("unit_id", Ty::Int),
                fk("contractor_id", "contractor", "contractor_id"),
                col("unit_type", Ty::Varchar(16)),
                col("callsign", Ty::Varchar(16)),
                col("payload_kg", Ty::Numeric(10, 2)),
                col("model_year", Ty::Int),
            ],
        );
        for i in 0..self.sizing.service_units {
            let id = i as i64 + 1;
            let contractor = *self.rng.pick(&self.contractors.clone());
            let kind = *self.rng.pick(pools::SERVICE_UNIT_TYPES);
            let callsign = format!("SOL-{}-{:03}", self.letters(2), self.rng.int(100, 999));
            let payload = self.dec(500.0, 24_000.0, 2);
            let year = self.rng.int(2014, 2023);
            self.units_by_contractor
                .entry(contractor.id)
                .or_default()
                .push(id);
            t.push(vec![
                Val::Int(id),
                Val::Int(contractor.id),
                Val::Text(kind.into()),
                Val::Text(callsign),
                payload,
                Val::Int(year),
            ]);
        }
        t
    }

    pub(crate) fn gen_supplier(&mut self) -> Table {
        let mut t = Table::new(
            "supplier",
            vec![
                col("supplier_id", Ty::Int),
                fk("city_id", "city", "city_id"),
                col("name", Ty::Varchar(80)),
                col("quality_rating", Ty::Numeric(3, 1)),
                col("since_date", Ty::Date),
                nul("logo", Ty::Blob),
            ],
        );
        for i in 0..self.sizing.suppliers {
            let id = i as i64 + 1;
            let city = *self.rng.pick(&self.cities.clone());
            let name = self.company(pools::COMPANY_HEADS, pools::COMPANY_TAILS);
            let rating = self.dec_normal(4.2, 0.55, 2.0, 5.0, 1);
            let since = self.rng.int(ymd(2009, 1, 1) as i64, last_day() as i64) as i32;
            let logo = if self.rng.chance(0.65) {
                self.blob("supplier")
            } else {
                Val::Null
            };
            self.suppliers.push(id);
            t.push(vec![
                Val::Int(id),
                Val::Int(city.id),
                Val::Text(name),
                rating,
                Val::Date(since),
                logo,
            ]);
        }
        t
    }

    pub(crate) fn gen_product(&mut self) -> Table {
        let mut t = Table::new(
            "product",
            vec![
                col("product_id", Ty::Int),
                fk("category_id", "product_category", "category_id"),
                fk("supplier_id", "supplier", "supplier_id"),
                fk("uom_id", "unit_of_measure", "uom_id"),
                col("sku", Ty::Varchar(24)),
                col("name", Ty::Varchar(120)),
                nul("description", Ty::Varchar(450)),
                nul("rich_notes", Ty::Varchar(600)),
                col("unit_price", Ty::Numeric(12, 2)),
                fk_text("currency_code", "currency", "currency_code", 3),
                col("rated_kw", Ty::Numeric(10, 2)),
                col("weight_kg", Ty::Numeric(10, 2)),
                col("efficiency_pct", Ty::Numeric(5, 2)),
                col("is_high_voltage", Ty::Bool),
                col("is_active", Ty::Bool),
                nul("image", Ty::Blob),
            ],
        );
        for i in 0..self.sizing.products {
            let id = i as i64 + 1;
            let category = *self.rng.pick(&self.leaf_categories.clone());
            let supplier = *self.rng.pick(&self.suppliers.clone());
            let uom = *self.rng.pick(&self.uoms.clone());
            let qual = *self.rng.pick(pools::PRODUCT_QUALIFIERS);
            let noun = *self.rng.pick(pools::PRODUCT_NOUNS);
            let ccy = *self.rng.pick(&self.currencies.clone());
            let price = self.money_skewed(2_400.0, 1.1).clamp(15_000, 15_000_000);
            let rated_kw = self.dec_skewed(150.0, 1.0, 2);
            let weight = self.dec_skewed(180.0, 1.0, 2);
            let efficiency = self.dec_normal(97.4, 1.4, 88.0, 99.6, 2);
            let high_voltage = self.rng.chance(0.18);
            let warranty = self.rng.pick(pools::WARRANTY_TERMS).1;
            let description = if self.rng.chance(0.85) {
                Val::Text(format!(
                    "{qual} {noun} engineered for utility interconnect and harsh-climate operation. \
                     Includes {warranty}, factory burn-in test report, and IEEE 1547-2018 compliance."
                ))
            } else {
                Val::Null
            };
            let rich_notes = if self.rng.chance(0.45) {
                let badge = if high_voltage {
                    "<b>WARNING:</b> High-voltage lockout required."
                } else {
                    "<i>Field-serviceable low-voltage assembly.</i>"
                };
                Val::Text(format!(
                    "<p><b>{qual} {noun}</b> — Firmware rev 4.{}. {badge} Tested to UL 1741 SA.</p>",
                    id % 9
                ))
            } else {
                Val::Null
            };
            let image = if self.rng.chance(0.75) {
                self.blob("product")
            } else {
                Val::Null
            };
            self.products.push(ProductIx {
                id,
                price_cents: price,
            });
            t.push(vec![
                Val::Int(id),
                Val::Int(category),
                Val::Int(supplier),
                Val::Int(uom),
                Val::Text(format!("SOL-{id:05}")),
                Val::Text(format!("{qual} {noun} {}", 100 + (id % 900))),
                description,
                rich_notes,
                Val::Dec(price, 2),
                Val::Text(ccy.into()),
                rated_kw,
                weight,
                efficiency,
                Val::Bool(high_voltage),
                Val::Bool(self.rng.chance(0.92)),
                image,
            ]);
        }
        t
    }

    pub(crate) fn gen_customer(&mut self) -> Table {
        let mut t = Table::new(
            "customer",
            vec![
                col("customer_id", Ty::Int),
                fk("city_id", "city", "city_id"),
                fk("industry_id", "industry", "industry_id"),
                col("name", Ty::Varchar(120)),
                col("account_code", Ty::Varchar(16)),
                col("street_address", Ty::Varchar(120)),
                col("postal_code", Ty::Varchar(16)),
                col("credit_limit", Ty::Numeric(14, 2)),
                fk_text("currency_code", "currency", "currency_code", 3),
                col("since_date", Ty::Date),
                fk("account_rep_id", "employee", "employee_id"),
                col("tier", Ty::Varchar(16)),
                col("is_active", Ty::Bool),
                nul("logo", Ty::Blob),
            ],
        );
        let industries = pools::INDUSTRIES.len() as i64;
        let mut running = 0.0f64;
        for i in 0..self.sizing.customers {
            let id = i as i64 + 1;
            let city = self.weighted_city();
            let industry = self.rng.int(1, industries);
            let name = self.company(pools::COMPANY_HEADS, pools::COMPANY_TAILS);
            let street = format!(
                "{} {}",
                self.rng.int(100, 9950),
                self.rng.pick(pools::STREET_NAMES)
            );
            let postal = format!("{:05}", self.rng.int(10_000, 99_999));
            let rep = *self.rng.pick(&self.account_reps.clone());
            // Pareto 80/20 spend weight.
            let weight = self.rng.pareto(1.0, 1.08);
            running += weight;
            self.customer_cum.push(running);
            let tier = if weight > 12.0 {
                "STRATEGIC"
            } else if weight > 4.0 {
                "KEY"
            } else if weight > 1.7 {
                "STANDARD"
            } else {
                "SMALL"
            };
            let credit = Val::Dec(
                ((40_000.0 * weight).min(75_000_000.0) * 100.0).round() as i64,
                2,
            );
            let since =
                self.rng
                    .int(ymd(2012, 1, 1) as i64, ymd(2020, 12, 31) as i64) as i32;
            let logo = if self.rng.chance(0.60) {
                self.blob("customer")
            } else {
                Val::Null
            };
            self.customers.push(CustomerIx {
                id,
                city_id: city.id,
                ccy: city.ccy,
                account_rep_id: rep,
            });
            t.push(vec![
                Val::Int(id),
                Val::Int(city.id),
                Val::Int(industry),
                Val::Text(name),
                Val::Text(format!("ACCT-{id:05}")),
                Val::Text(street),
                Val::Text(postal),
                credit,
                Val::Text(city.ccy.into()),
                Val::Date(since),
                Val::Int(rep),
                Val::Text(tier.into()),
                Val::Bool(self.rng.chance(0.92)),
                logo,
            ]);
        }
        t
    }

    pub(crate) fn gen_customer_contact(&mut self) -> Table {
        let mut t = Table::new(
            "customer_contact",
            vec![
                col("contact_id", Ty::Int),
                fk("customer_id", "customer", "customer_id"),
                col("name", Ty::Varchar(96)),
                col("email", Ty::Varchar(120)),
                col("phone", Ty::Varchar(32)),
                col("role", Ty::Varchar(48)),
            ],
        );
        let mut cid = 0i64;
        for c in self.customers.clone() {
            let n = self.rng.int(1, 2);
            for _ in 0..n {
                cid += 1;
                let (first, last) = self.person();
                let role = *self.rng.pick(pools::CONTACT_ROLES);
                let email = format!(
                    "{}.{}@solstice-demo.example",
                    first.to_ascii_lowercase(),
                    last.to_ascii_lowercase()
                );
                let phone = format!("+1 (303) 555-{:04}", self.rng.int(100, 199));
                t.push(vec![
                    Val::Int(cid),
                    Val::Int(c.id),
                    Val::Text(format!("{first} {last}")),
                    Val::Text(email),
                    Val::Text(phone),
                    Val::Text(role.into()),
                ]);
            }
        }
        t
    }
}
