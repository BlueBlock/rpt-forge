import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);

const bundlePath = path.join(__dirname, "dist", "node", "rpt_wasm.js");
if (!fs.existsSync(bundlePath)) {
  console.error(
    `Missing built WASM bundle at ${bundlePath}. Run \`bash scripts/build-wasm.sh\` first.`,
  );
  process.exit(1);
}

const rpt = require(bundlePath);

// 1. Version
const ver = rpt.version();
assert.match(ver, /^\d+\.\d+\.\d+/, `unexpected version: ${ver}`);

// 2. Binary .rpt fixture inspect, convert, and multi-format offline render
const fixturePath = path.resolve(
  __dirname,
  "../../tests/fixtures/reports/worrall/SportsTeams.rpt",
);
const rptBytes = fs.readFileSync(fixturePath);

const overview = JSON.parse(rpt.inspectRpt(rptBytes));
assert.equal(overview.hasSavedData, true);
assert.ok(overview.counts.objects > 0, "expected decoded report objects");
assert.ok(overview.coverage.decodeRatio > 0.5, "expected valid decode ratio");

const kdl = rpt.rptToKdl(rptBytes);
assert.ok(kdl.includes("report"), "expected KDL root node");
const kdlOverview = JSON.parse(rpt.inspectKdl(kdl));
assert.equal(kdlOverview.counts.objects, overview.counts.objects);

const fullJson = rpt.rptToJson(rptBytes);
assert.ok(fullJson.includes("report_definition"), "expected report_definition JSON");
const kdlJson = rpt.kdlToJson(kdl);
assert.ok(kdlJson.includes("report_definition"), "expected KDL report_definition JSON");

const pdfOut = rpt.renderRpt(rptBytes, JSON.stringify({ format: "pdf", pages: "1" }));
try {
  assert.equal(pdfOut.format, "pdf");
  assert.equal(pdfOut.pageCount, 1);
  const bytes = pdfOut.bytes;
  assert.equal(Buffer.from(bytes.subarray(0, 5)).toString("ascii"), "%PDF-");
  const meta = JSON.parse(pdfOut.metadataJson());
  assert.equal(meta.format, "pdf");
  assert.equal(meta.pageCount, 1);
} finally {
  pdfOut.free();
}

const svgOut = rpt.renderRpt(rptBytes, JSON.stringify({ format: "svg", page: 1 }));
try {
  assert.ok(svgOut.text().includes("<svg"), "expected SVG markup");
} finally {
  svgOut.free();
}

const htmlOut = rpt.renderRpt(rptBytes, JSON.stringify({ format: "html" }));
try {
  assert.ok(htmlOut.text().includes("<!DOCTYPE html>"), "expected HTML5 document");
} finally {
  htmlOut.free();
}

const xlsxOut = rpt.renderRpt(rptBytes, JSON.stringify({ format: "xlsx", dataOnly: true }));
try {
  const bytes = xlsxOut.bytes;
  assert.equal(bytes[0], 0x50);
  assert.equal(bytes[1], 0x4b);
} finally {
  xlsxOut.free();
}

// 3. Inline KDL + jsonData + uflPack + live Alert builtins + triggered alerts metadata
const sampleKdl = `
report version=1 {
    page orientation=portrait paper=letter content-width=10800 content-height=14400 margin-left=720 margin-right=720 margin-top=720 margin-bottom=720
    database {
        table t {
            column item value-type=string short-name=item long-name=t.item
            column amount value-type=number short-name=amount long-name=t.amount
        }
    }
    fields {
        formula AmtWords value-type=string "SpellNumber({t.amount})"
        formula AlertNote value-type=string "If IsAlertTriggered(\\"HighAmount\\") Then AlertMessage(\\"HighAmount\\") Else \\"OK\\""
    }
    alert HighAmount condition="{t.amount} >= 100" message="\\"High: \\" + ToText({t.amount}, 0)"
    layout {
        area DetailArea1 kind=detail {
            section DetailSection1 height=360 {
                field Item x=0 y=0 w=2500 h=240 src="{t.item}" kind=database
                field Words x=2600 y=0 w=4200 h=240 src="{@AmtWords}" kind=formula
                field Status x=6900 y=0 w=2500 h=240 src="{@AlertNote}" kind=formula
            }
        }
    }
}
`;

const csvOut = rpt.renderKdl(
  sampleKdl,
  JSON.stringify({
    format: "csv",
    uflPack: "common",
    jsonData: [
      { item: "Sensor", amount: 42 },
      { item: "Breaker", amount: 125 },
    ],
  }),
);
try {
  const csv = csvOut.text();
  assert.ok(csv.includes("Sensor") && csv.includes("Forty-Two") && csv.includes("OK"), csv);
  assert.ok(
    csv.includes("Breaker") && csv.includes("One Hundred Twenty-Five") && csv.includes("High: 125"),
    csv,
  );
  const meta = JSON.parse(csvOut.metadataJson());
  assert.equal(meta.rowCount, 2);
  assert.equal(meta.alerts.length, 1);
  assert.equal(meta.alerts[0].name, "HighAmount");
  assert.equal(meta.alerts[0].message, "High: 125");
  assert.deepEqual(meta.alerts[0].recordNumbers, [2]);
} finally {
  csvOut.free();
}

console.log(`rpt-forge-wasm v${ver} Node.js E2E checks passed.`);
