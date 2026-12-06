# Solstice Energy & Grid Systems — database schema contract

Canonical 39-table + 2-view catalog for the synthetic **Solstice** database. Authoritative generated DDL lives in
[`apps/solstice-seed/schema.sql`](../../apps/solstice-seed/schema.sql) and is guarded by a unit test against
`apps/solstice-seed`.

**Conventions.** Portable ANSI types target PostgreSQL (`--dialect postgres`, primary CI harness) and SQLite
(`--dialect sqlite`). Only `BYTEA`↔`BLOB`, `BOOLEAN`↔`INTEGER`, and `DATE`/`TIMESTAMP`↔`TEXT` vary by dialect.
High-volume child tables use `BIGINT` keys (`order_line`, `invoice_line`, `job_stage`, `telemetry_event`,
`operating_charge`). `→ table` marks a foreign key; *(null)* marks a nullable column (`IsNull`/`HasValue`).

---

## Relationships at a glance

- **Geo hierarchy:** `region` → `country` → `state_province` → `city` → (`site`, `customer`, `supplier`).
- **Product hierarchy:** `product_category` self-references (`parent_id`) → `product` → `order_line`.
- **Org hierarchy:** `department` self-references (`parent_id`); `employee.manager_id` self-references.
- **Hardware commercial chain:** `sales_order` → `order_line`; `sales_order` → `invoice` → `invoice_line` → `payment`.
- **Generation & dispatch chain:** `work_order` (aliased `dispatch_site_id` + `target_site_id` → `site`) →
  `job_stage` → `telemetry_event`, plus `operating_charge` hanging off `work_order`.
- **Contractors & fleet:** `contractor` → `service_unit`; referenced by `work_order` and `job_stage`.
- **Market / Projects / KPI:** `market_price`, `exchange_rate`; `project` → `project_task`; `contractor_scorecard` →
  `contractor`.

---

## 1. Reference / lookup tables (16 tables)

- **`region`** (`region_id`, `code`, `name`) — `NAM`, `EUR`, `APAC`, `LATAM`, `MEA`.
- **`currency`** (`currency_code` PK, `name`, `symbol`, `decimal_places`) — 24 ISO 4217 currencies.
- **`country`** (`country_id`, `region_id → region`, `iso2`, `iso3`, `name`, `currency_code → currency`).
- **`state_province`** (`province_id`, `country_id → country`, `code`, `name`).
- **`city`** (`city_id`, `province_id → state_province`, `name`, `latitude`, `longitude`, `population`).
- **`industry`** (`industry_id`, `name`) — 12 utility/commercial verticals.
- **`product_category`** (`category_id`, `parent_id → product_category` *(null)*, `name`, `depth`) — 3-level hierarchy.
- **`unit_of_measure`** (`uom_id`, `code`, `name`) — `EA`, `KW`, `MWH`, `RACK`, `KIT`, `M`, `SET`, `SKID`.
- **`warranty_term`** (`warranty_id`, `code`, `name`) — `STD2`, `EXT5`, `PRO10`, `PERF25`.
- **`energy_source`** (`source_id`, `code`, `name`) — `SOLAR`, `WIND`, `BESS`, `HYDRO`.
- **`sla_tier`** (`tier_id`, `code`, `name`, `target_restore_hours`) — `ROUTINE` (120h), `STANDARD` (48h), `PRIORITY` (16h), `CRITICAL` (4h).
- **`order_status`** / **`work_order_status`** / **`payment_status`** (`id`, `code`, `name`, `sort_order`).
- **`commodity_index`** (`index_id`, `code`, `name`) — `PWR_ERCOT`, `PWR_DE`, `CARBON_EU`, `REC_US`.
- **`charge_type`** (`charge_id`, `code`, `name`) — `LABOR`, `PARTS`, `PEAK_DISPATCH`, `INTERCONNECT`, `COMPLIANCE`.

---

## 2. Master tables (9 tables)

### `department`
`department_id` INT PK, `parent_id → department` *(null)*, `name` VARCHAR(64).

### `employee` · 200 → 20k
`employee_id` INT PK, `department_id → department`, `manager_id → employee` *(null)*, `first_name` VARCHAR(48),
`last_name` VARCHAR(48), `title` VARCHAR(64), `hire_date` DATE, `salary` NUMERIC(12,2), `currency_code → currency`,
`region_id → region`, `photo` BYTEA *(null)*, `is_active` BOOLEAN.

### `site` · 120 → 12k
`site_id` INT PK, `city_id → city`, `primary_source_id → energy_source`, `site_type` VARCHAR(16)
(`SOLAR_PARK`/`WIND_FARM`/`BESS_YARD`/`SUBSTATION`/`HYDRO_PLANT`), `code` VARCHAR(16), `name` VARCHAR(80),
`capacity_mw` NUMERIC(10,2), `commissioned_date` DATE, `image` BYTEA *(null)*.

### `contractor` · 40 → 4k
`contractor_id` INT PK (`1` = deliberate SLA outlier), `name` VARCHAR(80), `primary_source_id → energy_source`,
`vendor_code` VARCHAR(10), `is_internal_crew` BOOLEAN, `logo` BYTEA *(null)*.

### `service_unit` · 200 → 20k
`unit_id` INT PK, `contractor_id → contractor`, `unit_type` VARCHAR(16), `callsign` VARCHAR(16),
`payload_kg` NUMERIC(10,2), `model_year` INT.

### `supplier` · 120 → 12k
`supplier_id` INT PK, `city_id → city`, `name` VARCHAR(80), `quality_rating` NUMERIC(3,1), `since_date` DATE,
`logo` BYTEA *(null)*.

### `product` · 800 → 80k
`product_id` INT PK, `category_id → product_category`, `supplier_id → supplier`, `uom_id → unit_of_measure`,
`sku` VARCHAR(24), `name` VARCHAR(120), `description` VARCHAR(450) *(null, CanGrow)*,
`rich_notes` VARCHAR(600) *(null, HTML/RTF for P28)*, `unit_price` NUMERIC(12,2), `currency_code → currency`,
`rated_kw` NUMERIC(10,2), `weight_kg` NUMERIC(10,2), `efficiency_pct` NUMERIC(5,2),
`is_high_voltage` BOOLEAN *(conditional alert badge, R02)*, `is_active` BOOLEAN, `image` BYTEA *(null, R02)*.

### `customer` · 400 → 40k
`customer_id` INT PK, `city_id → city`, `industry_id → industry`, `name` VARCHAR(120), `account_code` VARCHAR(16),
`street_address` VARCHAR(120) *(P26 labels)*, `postal_code` VARCHAR(16) *(P26 labels)*, `credit_limit` NUMERIC(14,2),
`currency_code → currency`, `since_date` DATE, `account_rep_id → employee`,
`tier` VARCHAR(16) (`STRATEGIC`/`KEY`/`STANDARD`/`SMALL`, Pareto-driven), `is_active` BOOLEAN, `logo` BYTEA *(null)*.

### `customer_contact` · ~600 → ~60k
`contact_id` INT PK, `customer_id → customer`, `name` VARCHAR(96), `email` VARCHAR(120) (`@solstice-demo.example`),
`phone` VARCHAR(32), `role` VARCHAR(48).

---

## 3. Fact / transactional tables (9 tables)

- **`sales_order`** (~1.5k → ~150k): `order_id`, `customer_id → customer`, `order_date`, `required_date`,
  `status_id → order_status`, `currency_code → currency`, `account_rep_id → employee`, `ship_to_city_id → city`,
  `warranty_id → warranty_term`, `total_amount` NUMERIC(14,2).
- **`order_line`** (~5k → ~500k): `order_line_id` BIGINT PK, `order_id → sales_order`, `product_id → product`,
  `quantity`, `unit_price`, `discount_pct` NUMERIC(5,2), `line_amount` NUMERIC(14,2).
- **`invoice`** (~1.3k → ~130k): `invoice_id`, `order_id → sales_order`, `customer_id → customer`, `invoice_date`,
  `due_date`, `currency_code → currency`, `amount_net`, `tax_amount`, `amount_gross` *(negative on `VOID` credit memos)*,
  `status_id → payment_status`.
- **`invoice_line`** (~2k → ~200k): `invoice_line_id` BIGINT PK, `invoice_id → invoice`,
  `order_line_id` BIGINT `→ order_line`, `amount` NUMERIC(14,2).
- **`payment`** (~1.2k → ~120k): `payment_id`, `invoice_id → invoice`, `payment_date`, `amount`, `method`,
  `currency_code → currency`.
- **`work_order`** (~1k → ~100k): `work_order_id`, `order_id → sales_order` *(null)*, `contractor_id → contractor`,
  `dispatch_site_id → site`, `target_site_id → site`, `source_id → energy_source`, `sla_tier_id → sla_tier`,
  `status_id → work_order_status`, `logged_date`, `planned_dispatch`, `actual_dispatch`, `planned_restore`,
  `actual_restore` *(null if open)*, `affected_mw`, `energy_lost_mwh`, `repair_cost`, `currency_code → currency`,
  `crew_hours`.
- **`job_stage`** (~2.4k → ~240k): `stage_id` BIGINT PK, `work_order_id → work_order`, `sequence`,
  `from_site_id → site`, `to_site_id → site`, `source_id → energy_source`, `contractor_id → contractor`,
  `unit_id → service_unit`, `planned_start`, `actual_start`, `planned_end`, `actual_end`, `travel_km`, `stage_cost`.
- **`telemetry_event`** (~10k → ~1M, perf driver): `event_id` BIGINT PK, `work_order_id → work_order`,
  `stage_id` BIGINT `→ job_stage`, `event_time` TIMESTAMP, `event_type` VARCHAR(30), `site_id → site`,
  `city_id → city`, `output_mw` NUMERIC(10,3), `ambient_temp_c` NUMERIC(5,2) *(null)*, `notes` VARCHAR(200) *(null)*.
- **`operating_charge`** (~2.8k → ~280k): `charge_id` BIGINT PK, `work_order_id → work_order`,
  `charge_type_id → charge_type`, `amount` NUMERIC(14,2) *(summer `PEAK_DISPATCH` surge)*, `currency_code → currency`.

---

## 4. Market, projects & KPI tables (5 tables)

- **`market_price`** (PK `(index_id, price_date)`): `index_id → commodity_index`, `price_date`, `open`, `high`, `low`,
  `close` NUMERIC(10,4), `volume_mwh` BIGINT — mid-2022 heatwave spike (R13).
- **`exchange_rate`** (PK `(currency_code, rate_date)`): `currency_code → currency`, `rate_date`,
  `rate_to_usd` NUMERIC(14,8).
- **`project`**: `project_id`, `name`, `site_id → site`, `region_id → region`, `project_manager_id → employee`,
  `start_date`, `planned_end_date`, `actual_end_date` *(null)*, `budget` NUMERIC(16,2),
  `actual_spend` NUMERIC(16,2) *(~33% over budget for R18)*, `currency_code → currency`,
  `status_id` INT (`1=PLANNED, 2=ACTIVE, 3=DONE, 4=ON_HOLD`).
- **`project_task`**: `task_id`, `project_id → project`, `name`, `start_date`, `end_date`, `pct_complete`,
  `predecessor_task_id → project_task` *(null)*, `assigned_to → employee`, `phase`.
- **`contractor_scorecard`**: `scorecard_id`, `contractor_id → contractor`, `period_month`, `on_time_pct`, `rework_rate`,
  `cost_index`, `crew_utilization`, `safety_incidents` (`contractor_id = 1` = deliberate outlier, R09).

---

## 5. Helper views (`tests/solstice/sql/pg-init/25-solstice-views.sql`)

- **`invoice_payment_totals(invoice_id, paid_total)`** — sum of `payment.amount` per `invoice_id`.
- **`exchange_rate_latest(currency_code, rate_to_usd)`** — single latest FX rate per currency.
