//! Fixed, hand-authored data pools for Solstice Energy & Grid Systems.
//!
//! Real ISO reference codes paired with completely fictional, domain-authentic
//! energy/grid name fragments. Every list is a `const` slice so iteration order
//! is deterministic across all platforms.

/// World service regions: `(code, name)`.
pub(crate) const REGIONS: &[(&str, &str)] = &[
    ("NAM", "North America"),
    ("EUR", "Europe"),
    ("APAC", "Asia Pacific"),
    ("LATAM", "Latin America"),
    ("MEA", "Middle East & Africa"),
];

/// ISO 4217 currencies: `(code, name, symbol, decimal_places)`.
pub(crate) const CURRENCIES: &[(&str, &str, &str, u8)] = &[
    ("USD", "US Dollar", "$", 2),
    ("EUR", "Euro", "\u{20ac}", 2),
    ("GBP", "Pound Sterling", "\u{a3}", 2),
    ("JPY", "Japanese Yen", "\u{a5}", 0),
    ("CNY", "Chinese Yuan", "\u{a5}", 2),
    ("CHF", "Swiss Franc", "Fr", 2),
    ("CAD", "Canadian Dollar", "$", 2),
    ("AUD", "Australian Dollar", "$", 2),
    ("SGD", "Singapore Dollar", "$", 2),
    ("HKD", "Hong Kong Dollar", "$", 2),
    ("INR", "Indian Rupee", "\u{20b9}", 2),
    ("BRL", "Brazilian Real", "R$", 2),
    ("MXN", "Mexican Peso", "$", 2),
    ("ZAR", "South African Rand", "R", 2),
    ("AED", "UAE Dirham", "\u{62f}.\u{625}", 2),
    ("SAR", "Saudi Riyal", "\u{fdfc}", 2),
    ("SEK", "Swedish Krona", "kr", 2),
    ("NOK", "Norwegian Krone", "kr", 2),
    ("PLN", "Polish Zloty", "z\u{142}", 2),
    ("TRY", "Turkish Lira", "\u{20ba}", 2),
    ("KRW", "South Korean Won", "\u{20a9}", 0),
    ("NZD", "New Zealand Dollar", "$", 2),
    ("DKK", "Danish Krone", "kr", 2),
    ("ILS", "Israeli New Shekel", "\u{20aa}", 2),
];

/// Countries: `(iso2, iso3, name, region_code, currency_code)`.
pub(crate) const COUNTRIES: &[(&str, &str, &str, &str, &str)] = &[
    ("US", "USA", "United States", "NAM", "USD"),
    ("CA", "CAN", "Canada", "NAM", "CAD"),
    ("DE", "DEU", "Germany", "EUR", "EUR"),
    ("FR", "FRA", "France", "EUR", "EUR"),
    ("NL", "NLD", "Netherlands", "EUR", "EUR"),
    ("IT", "ITA", "Italy", "EUR", "EUR"),
    ("ES", "ESP", "Spain", "EUR", "EUR"),
    ("IE", "IRL", "Ireland", "EUR", "EUR"),
    ("BE", "BEL", "Belgium", "EUR", "EUR"),
    ("AT", "AUT", "Austria", "EUR", "EUR"),
    ("PT", "PRT", "Portugal", "EUR", "EUR"),
    ("FI", "FIN", "Finland", "EUR", "EUR"),
    ("GR", "GRC", "Greece", "EUR", "EUR"),
    ("SK", "SVK", "Slovakia", "EUR", "EUR"),
    ("SI", "SVN", "Slovenia", "EUR", "EUR"),
    ("HR", "HRV", "Croatia", "EUR", "EUR"),
    ("GB", "GBR", "United Kingdom", "EUR", "GBP"),
    ("CH", "CHE", "Switzerland", "EUR", "CHF"),
    ("SE", "SWE", "Sweden", "EUR", "SEK"),
    ("NO", "NOR", "Norway", "EUR", "NOK"),
    ("DK", "DNK", "Denmark", "EUR", "DKK"),
    ("PL", "POL", "Poland", "EUR", "PLN"),
    ("TR", "TUR", "Turkey", "EUR", "TRY"),
    ("MX", "MEX", "Mexico", "LATAM", "MXN"),
    ("BR", "BRA", "Brazil", "LATAM", "BRL"),
    ("CN", "CHN", "China", "APAC", "CNY"),
    ("JP", "JPN", "Japan", "APAC", "JPY"),
    ("SG", "SGP", "Singapore", "APAC", "SGD"),
    ("HK", "HKG", "Hong Kong", "APAC", "HKD"),
    ("IN", "IND", "India", "APAC", "INR"),
    ("AU", "AUS", "Australia", "APAC", "AUD"),
    ("KR", "KOR", "South Korea", "APAC", "KRW"),
    ("NZ", "NZL", "New Zealand", "APAC", "NZD"),
    ("AE", "ARE", "United Arab Emirates", "MEA", "AED"),
    ("SA", "SAU", "Saudi Arabia", "MEA", "SAR"),
    ("ZA", "ZAF", "South Africa", "MEA", "ZAR"),
    ("IL", "ISR", "Israel", "MEA", "ILS"),
];

/// Customer market verticals.
pub(crate) const INDUSTRIES: &[&str] = &[
    "Municipal Utility",
    "Investor-Owned Utility",
    "Hyperscale Data Center",
    "Industrial Manufacturing",
    "Commercial Microgrid",
    "Port & Marine Electrification",
    "Rail & Transit Authority",
    "Agricultural Co-op",
    "University Campus",
    "Healthcare Network",
    "Mining & Minerals",
    "Telecom Infrastructure",
];

/// Top-level catalog divisions (depth 1).
pub(crate) const CATEGORY_DIVISIONS: &[&str] = &[
    "Power Conversion",
    "Energy Storage",
    "Grid Protection & Switchgear",
    "Metering & Telemetry",
    "Solar & Wind Balance-of-System",
];

/// Mid-level catalog families (depth 2).
pub(crate) const CATEGORY_FAMILIES: &[&str] = &[
    "Utility-Scale Inverters",
    "Modular BESS Racks",
    "Medium-Voltage Breakers",
    "Step-Up Transformers",
    "Revenue-Grade Smart Meters",
    "SCADA Edge Controllers",
    "String Combiner Enclosures",
    "Thermal Management Skids",
    "Protection Relays",
    "Substation Reclosers",
];

/// Product qualifiers and nouns (leaf classes + equipment names).
pub(crate) const PRODUCT_QUALIFIERS: &[&str] = &[
    "Helios", "GridCore", "Apex", "Vector", "Terra", "Nova", "Pulse", "Stratos", "Omni",
    "Vanguard", "Titan", "Aurora",
];

pub(crate) const PRODUCT_NOUNS: &[&str] = &[
    "Inverter",
    "Transformer",
    "Switchgear Panel",
    "Battery Rack",
    "Smart Meter",
    "RTU Gateway",
    "Recloser",
    "Combiner Box",
    "Harmonic Filter",
    "Protection Relay",
    "Busway Module",
    "Cooling Skid",
];

/// Units of measure: `(code, name)`.
pub(crate) const UNITS: &[(&str, &str)] = &[
    ("EA", "Each"),
    ("KW", "Kilowatt"),
    ("MWH", "Megawatt-Hour"),
    ("RACK", "Battery Rack"),
    ("KIT", "Assembly Kit"),
    ("M", "Meter"),
    ("SET", "Matched Set"),
    ("SKID", "Pre-Wired Skid"),
];

/// Warranty and service terms: `(code, name)`.
pub(crate) const WARRANTY_TERMS: &[(&str, &str)] = &[
    ("STD2", "Standard 2-Year Hardware"),
    ("EXT5", "Extended 5-Year Field Swap"),
    ("PRO10", "Pro 10-Year Utility SLA"),
    ("PERF25", "25-Year Output Guarantee"),
];

/// Clean-energy source lookup: `(code, name)`.
pub(crate) const ENERGY_SOURCES: &[(&str, &str)] = &[
    ("SOLAR", "Utility Solar"),
    ("WIND", "Onshore & Offshore Wind"),
    ("BESS", "Battery Storage"),
    ("HYDRO", "Run-of-River Hydro"),
];

/// SLA response tiers: `(code, name, target_restore_hours)`.
pub(crate) const SLA_TIERS: &[(&str, &str, i64)] = &[
    ("ROUTINE", "Routine Scheduled", 120),
    ("STANDARD", "Standard Response", 48),
    ("PRIORITY", "Priority Dispatch", 16),
    ("CRITICAL", "Critical Grid Emergency", 4),
];

/// Hardware order statuses: `(code, name, sort_order)`.
pub(crate) const ORDER_STATUSES: &[(&str, &str, i64)] = &[
    ("QUOTED", "Quoted", 1),
    ("APPROVED", "Approved", 2),
    ("STAGING", "Factory Staging", 3),
    ("SHIPPED", "Shipped", 4),
    ("DELIVERED", "Delivered", 5),
    ("CANCELLED", "Cancelled", 6),
];

/// Field work-order statuses: `(code, name, sort_order)`.
pub(crate) const WORK_ORDER_STATUSES: &[(&str, &str, i64)] = &[
    ("LOGGED", "Logged", 1),
    ("DISPATCHED", "Dispatched", 2),
    ("ONSITE", "Crew On-Site", 3),
    ("TESTING", "Sync & Testing", 4),
    ("RESTORED", "Restored", 5),
    ("ESCALATED", "Escalated", 6),
];

/// Invoice payment statuses: `(code, name, sort_order)`.
pub(crate) const PAYMENT_STATUSES: &[(&str, &str, i64)] = &[
    ("OPEN", "Open", 1),
    ("PART", "Partially Paid", 2),
    ("PAID", "Paid", 3),
    ("OVERDUE", "Overdue", 4),
    ("VOID", "Credit / Void", 5),
];

/// Wholesale electricity & carbon commodity indices: `(code, name)`.
pub(crate) const COMMODITY_INDICES: &[(&str, &str)] = &[
    ("PWR_ERCOT", "ERCOT West Hub Peak ($/MWh)"),
    ("PWR_DE", "Germany Baseload Spot (EUR/MWh)"),
    ("CARBON_EU", "EU ETS Carbon Allowance (EUR/tCO2)"),
    ("REC_US", "US National Green-e REC ($/MWh)"),
];

/// Operating charge types: `(code, name)`.
pub(crate) const CHARGE_TYPES: &[(&str, &str)] = &[
    ("LABOR", "Field Engineering Labor"),
    ("PARTS", "Replacement Spares"),
    ("PEAK_DISPATCH", "Peak-Demand Dispatch Surcharge"),
    ("INTERCONNECT", "Grid Interconnect Fee"),
    ("COMPLIANCE", "NERC / Compliance Testing"),
];

pub(crate) const SERVICE_UNIT_TYPES: &[&str] =
    &["BUCKET_TRUCK", "CRANE", "MOBILE_LAB", "DRONE_KIT"];

pub(crate) const TELEMETRY_EVENT_TYPES: &[&str] = &[
    "ALERT",
    "DISPATCHED",
    "ISOLATED",
    "INSPECTED",
    "PART_SWAPPED",
    "SYNCED",
    "FAULT",
];

pub(crate) const PAYMENT_METHODS: &[&str] = &["ACH", "WIRE", "CHECK", "CARD"];

pub(crate) const PROVINCE_ADJ: &[&str] = &[
    "High", "Upper", "Lower", "West", "East", "North", "South", "Central", "Mesa", "Valley",
];

pub(crate) const PROVINCE_NOUN: &[&str] = &[
    "Basin",
    "Plateau",
    "Ridge",
    "Corridor",
    "Plains",
    "Coast",
    "Highlands",
    "District",
];

pub(crate) const CITY_HEADS: &[&str] = &[
    "Sun", "Clear", "Red", "Cedar", "Silver", "Copper", "Stone", "Pine", "Mesa", "Wind", "River",
    "Canyon", "Summit", "Crest", "Meadow", "Harbor", "Granite", "Beacon",
];

pub(crate) const CITY_BODIES: &[&str] = &[
    "ridge", "view", "field", "brook", "haven", "springs", "valley", "ford", "falls", "crest",
    "port", "point", "bluff", "creek",
];

pub(crate) const STREET_NAMES: &[&str] = &[
    "Helios Way",
    "Gridline Blvd",
    "Substation Pkwy",
    "Kilowatt Ave",
    "Redstone Dr",
    "Clearwater Rd",
    "Mesa Ridge Ln",
    "Copper Creek Trl",
    "Turbine Cir",
    "Suncrest St",
    "Highline Ave",
    "Cascade Way",
];

pub(crate) const COMPANY_HEADS: &[&str] = &[
    "Sunburst",
    "Cleargrid",
    "Redrock",
    "Cascadia",
    "Highline",
    "Cobalt",
    "Bluepeak",
    "Ironwood",
    "Keystone",
    "Prairie",
    "Canyon",
    "Northwind",
    "Silverline",
    "Verdant",
    "Beacon",
    "Granite",
    "Mesa",
    "Aether",
    "Alpenglow",
    "Tidewater",
];

pub(crate) const COMPANY_TAILS: &[&str] = &[
    "Power Co.",
    "Grid Partners",
    "Energy Corp",
    "Utilities",
    "Renewables",
    "Municipal Electric",
    "Infrastructure",
    "Storage Group",
    "Electric Co-op",
    "Systems LLC",
];

pub(crate) const CONTRACTOR_HEADS: &[&str] = &[
    "Summit",
    "Voltline",
    "Apex",
    "Frontier",
    "Reliant",
    "Skyline",
    "Pinnacle",
    "Crosswind",
    "Heliostat",
    "Basin",
    "Ironclad",
    "Crestline",
];

pub(crate) const CONTRACTOR_TAILS: &[&str] = &[
    "Field Services",
    "Grid Maintenance",
    "High-Voltage Ops",
    "O&M Partners",
    "Turbine Tech",
    "Line Constructors",
];

pub(crate) const FIRST_NAMES: &[&str] = &[
    "Elena", "Marcus", "Priya", "Owen", "Hana", "Devon", "Sofia", "Liam", "Nadia", "Caleb",
    "Tessa", "Ravi", "Clara", "Noah", "Maya", "Grant", "Lin", "Mateo", "Zara", "Evan", "Anika",
    "Jonah", "Keiko", "Samir", "Freya", "Victor", "Amara", "Leo", "Ingrid", "Tariq",
];

pub(crate) const LAST_NAMES: &[&str] = &[
    "Vance",
    "Okafor",
    "Lindqvist",
    "Patel",
    "Morales",
    "Kowalski",
    "Sato",
    "Haddad",
    "Mercer",
    "Chandra",
    "Bauer",
    "Delgado",
    "Takahashi",
    "Benson",
    "Alvarez",
    "Nordin",
    "Reyes",
    "Keller",
    "Farouk",
    "Sorensen",
    "Chen",
    "Whitaker",
    "Navarro",
    "Ibrahim",
    "Holm",
    "Das",
    "Castillo",
    "Fletcher",
    "Olsen",
    "Ramirez",
];

pub(crate) const TITLES: &[&str] = &[
    "Grid Systems Engineer",
    "Substation Specialist",
    "SCADA Telemetry Analyst",
    "Field Operations Lead",
    "Power Electronics Engineer",
    "Interconnect Coordinator",
    "Reliability Engineer",
    "Energy Markets Analyst",
    "Commissioning Specialist",
    "Quality Assurance Lead",
];

pub(crate) const CONTACT_ROLES: &[&str] = &[
    "VP of Grid Operations",
    "Director of Procurement",
    "Accounts Payable Lead",
    "Chief Electrical Engineer",
    "Plant Manager",
    "Asset Management Lead",
];

/// Brand-aligned deterministic swatch colors for generated 4x4 placeholder PNGs.
pub(crate) const BLOB_COLORS: &[(&str, [u8; 3])] = &[
    ("site", [27, 42, 56]),        // Deep Slate #1B2A38
    ("contractor", [45, 106, 79]), // Grid Sage #2D6A4F
    ("supplier", [100, 116, 139]), // Muted Slate #64748B
    ("product", [217, 119, 6]),    // Solar Amber #D97706
    ("employee", [51, 65, 85]),    // Slate 700
    ("customer", [15, 118, 110]),  // Deep Teal accent
];
