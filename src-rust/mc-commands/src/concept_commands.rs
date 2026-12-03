//! MacroCoder concept commands for the existing MacroBuilder command registry.
//!
//! These commands are intentionally JSON-only so the IDE can receive concept
//! envelopes from the main backend, terminal, or security runtime without tight
//! coupling to any one crate.

use crate::{Command, CommandRegistry};
use anyhow::Result;
use serde_json::{json, Value};

pub fn register_concept_commands(registry: &mut CommandRegistry) {
    registry.register(Command {
        id: "macrocoder.tools.realOssReview",
        handler: real_oss_review,
        description: "Show the v71 real OSS tool adapter registry",
    });
    registry.register(Command {
        id: "macrocoder.tools.securityAuditPlan",
        handler: real_security_audit_plan,
        description: "Plan Semgrep/CodeQL/Gitleaks security audit artifacts",
    });
    registry.register(Command {
        id: "macrocoder.tools.pythonAuditPlan",
        handler: real_python_audit_plan,
        description: "Plan Ruff/mypy/Bandit/pip-audit/OSV Python audit artifacts",
    });
    registry.register(Command {
        id: "macrocoder.tools.nextjsAuditPlan",
        handler: real_nextjs_audit_plan,
        description: "Plan ESLint/TypeScript/Next codemod/Playwright artifacts",
    });
    registry.register(Command {
        id: "macrocoder.tools.cyberLeanStackPlan",
        handler: real_cyber_lean_stack_plan,
        description: "Plan the lean cybersecurity adapter stack with safe gates",
    });
    registry.register(Command {
        id: "macrocoder.tools.websiteActiveAuditPlan",
        handler: real_website_active_audit_plan,
        description: "Plan owned-target DAST and recon artifacts",
    });
    registry.register(Command {
        id: "macrocoder.tools.apiFuzzContractPlan",
        handler: real_api_fuzz_contract_plan,
        description: "Plan Schemathesis/Dredd/RESTler API contract testing artifacts",
    });
    registry.register(Command {
        id: "macrocoder.tools.runtimeDefensePlan",
        handler: real_runtime_defense_plan,
        description: "Plan read-only runtime defense posture checks",
    });
    registry.register(Command {
        id: "macrocoder.tools.wafAuditPlan",
        handler: real_waf_audit_plan,
        description: "Plan WAF configuration validation checks",
    });
    registry.register(Command {
        id: "macrocoder.tools.wordpressAuditPlan",
        handler: real_wordpress_audit_plan,
        description: "Plan WordPress security audit artifacts",
    });
    registry.register(Command {
        id: "macrocoder.concept.preview",
        handler: concept_preview,
        description: "Preview a MacroCoder concept envelope inside the IDE",
    });
    registry.register(Command {
        id: "macrocoder.concept.diagnostics",
        handler: concept_diagnostics,
        description: "Convert concept envelope risk into IDE diagnostics",
    });
    registry.register(Command {
        id: "macrocoder.concept.status",
        handler: concept_status,
        description: "Build the MacroCoder concept status badge",
    });
    registry.register(Command {
        id: "macrocoder.mission.panel",
        handler: mission_panel,
        description: "Build a mission/concept panel payload for the workbench",
    });
    registry.register(Command {
        id: "macrocoder.security.overlay",
        handler: security_overlay,
        description: "Surface security/court/police concept warnings in the IDE",
    });
    registry.register(Command {
        id: "macrocoder.operational.webAnalyze",
        handler: operational_web_analyze,
        description: "Preview website/Next.js/FastAPI/Python operational analysis commands",
    });
    registry.register(Command {
        id: "macrocoder.operational.deeplearnReview",
        handler: operational_deeplearn_review,
        description: "Show DeepLearn operational integration review",
    });
    registry.register(Command {
        id: "macrocoder.operational.mentalOsReview",
        handler: operational_mental_os_review,
        description: "Show MentalOS operational integration review",
    });
    registry.register(Command {
        id: "macrocoder.operational.voiceReview",
        handler: operational_voice_review,
        description: "Show voice-stack operational integration review",
    });
    registry.register(Command {
        id: "macrocoder.platform.v80Status",
        handler: platform_v80_status,
        description: "Show v75-v80 platform layer status",
    });
    registry.register(Command {
        id: "macrocoder.artifacts.index",
        handler: artifact_index_panel,
        description: "Show the unified artifact index contract",
    });
    registry.register(Command {
        id: "macrocoder.deeplearn.outcomes",
        handler: deeplearn_outcomes_panel,
        description: "Show DeepLearn outcome recommendations",
    });
}

fn concept_preview(args: &[Value]) -> Result<Value> {
    let envelope = args.first().cloned().unwrap_or_else(|| json!({}));
    Ok(json!({
        "kind": "conceptPreview",
        "safe": true,
        "status": status_from(&envelope),
        "decorations": envelope.get("ideDecorations").cloned().unwrap_or_else(|| json!([])),
        "commandHints": terminal_action_hints(&envelope),
    }))
}

fn concept_diagnostics(args: &[Value]) -> Result<Value> {
    let envelope = args.first().cloned().unwrap_or_else(|| json!({}));
    let risk = risk_of(&envelope);
    let approval = envelope.get("approvalRequired").and_then(Value::as_bool).unwrap_or(false)
        || matches!(risk.as_str(), "high" | "critical");
    let mut diagnostics = Vec::new();
    if approval {
        diagnostics.push(json!({
            "code": "MC-CONCEPT-APPROVAL",
            "severity": if risk == "critical" { "error" } else { "warning" },
            "message": "Concept envelope requires approval before mutation/live execution",
            "source": "macrocoder-concept-runtime"
        }));
    }
    for note in envelope.get("securityNotes").and_then(Value::as_array).into_iter().flatten().take(64) {
        diagnostics.push(json!({
            "code": "MC-CONCEPT-SECURITY",
            "severity": "warning",
            "message": redact(note.as_str().unwrap_or("unsafe-note")),
            "source": "macrocoder-security"
        }));
    }
    Ok(Value::Array(diagnostics))
}

fn concept_status(args: &[Value]) -> Result<Value> {
    let envelope = args.first().cloned().unwrap_or_else(|| json!({}));
    Ok(status_from(&envelope))
}

fn mission_panel(args: &[Value]) -> Result<Value> {
    let envelope = args.first().cloned().unwrap_or_else(|| json!({}));
    Ok(json!({
        "title": "MacroCoder Mission Concept Panel",
        "status": status_from(&envelope),
        "route": {
            "ruler": label_of(&envelope, "primaryRole"),
            "archetype": label_of(&envelope, "dominantArchetype"),
            "fractal": label_of(&envelope, "fractalScope"),
            "cityZones": envelope.get("cityZones").cloned().unwrap_or_else(|| json!([])),
        },
        "agents": envelope.get("recommendedAgents").cloned().unwrap_or_else(|| json!([])),
        "model": envelope.get("recommendedModel").cloned().unwrap_or_else(|| json!({})),
        "terminalActions": envelope.get("terminalActions").cloned().unwrap_or_else(|| json!([])),
    }))
}

fn security_overlay(args: &[Value]) -> Result<Value> {
    let envelope = args.first().cloned().unwrap_or_else(|| json!({}));
    let risk = risk_of(&envelope);
    let city = envelope
        .get("cityZones")
        .and_then(Value::as_array)
        .map(|zones| zones.iter().take(64).cloned().collect::<Vec<_>>())
        .unwrap_or_else(Vec::new);
    let security_relevant = city.iter().any(|z| {
        let z = clean(z.as_str().unwrap_or("unknown-zone")).to_ascii_lowercase();
        z.contains("police") || z.contains("court") || z.contains("power")
    }) || matches!(risk.as_str(), "high" | "critical");
    Ok(json!({
        "kind": "securityOverlay",
        "enabled": security_relevant,
        "risk": risk,
        "notes": envelope.get("securityNotes").cloned().unwrap_or_else(|| json!([])),
        "approvalRequired": envelope.get("approvalRequired").and_then(Value::as_bool).unwrap_or(false),
    }))
}

fn operational_web_analyze(args: &[Value]) -> Result<Value> {
    let goal = args.first().and_then(Value::as_str).unwrap_or("analyze website nextjs fastapi python project");
    Ok(json!({
        "kind": "operationalCommandPreview",
        "goal": clean(goal),
        "commands": [
            {"id": "web.analyze", "slash": "/web analyze", "target": "backend+ide", "risk": "low"},
            {"id": "nextjs.to.axum.plan", "slash": "/nextjs migrate axum", "target": "backend+terminal+ide", "risk": "medium"},
            {"id": "fastapi.to.axum.plan", "slash": "/fastapi migrate axum", "target": "backend+ide", "risk": "medium"},
            {"id": "python.analyze", "slash": "/python analyze", "target": "backend+ide", "risk": "low"},
            {"id": "python.migrate.rust", "slash": "/python migrate rust", "target": "backend+terminal+ide", "risk": "high"}
        ],
        "safety": "dry-run first; migration commands require patch preview and rollback metadata"
    }))
}

fn operational_deeplearn_review(_args: &[Value]) -> Result<Value> {
    Ok(json!({
        "subsystem": "deeplearn",
        "verdict": "integrate via adapter",
        "usefulnessScore": 86,
        "keep": ["pattern memory", "RAG retrieval", "patch prediction", "repo manifest ingestion", "pattern cache"],
        "avoid": ["direct autonomous rewrite", "mandatory pattern-binary runtime", "silent auto-evolution"],
        "reason": "DeepLearn is excellent for reusable migration/refactor memory, but must enrich previewed work rather than mutate files directly."
    }))
}

fn operational_mental_os_review(_args: &[Value]) -> Result<Value> {
    Ok(json!({
        "subsystem": "mental_os",
        "verdict": "integrate via concept snapshots",
        "usefulnessScore": 72,
        "keep": ["fractal bindings", "archetype posture", "decision/security/egress signals", "bounded construct memory"],
        "avoid": ["default self-editing", "self-copy", "cloud mental auto-connect", "whole-tree terminal dependency"],
        "reason": "MentalOS is valuable as posture and risk intelligence; the mission/security layers must remain the authority for live actions."
    }))
}

fn operational_voice_review(_args: &[Value]) -> Result<Value> {
    Ok(json!({
        "subsystem": "voice",
        "verdict": "keep optional, local-first",
        "usefulnessScore": 64,
        "keep": ["intent parsing", "spoken ops summaries", "Swedish commands", "optional OpenAI/ElevenLabs TTS"],
        "avoid": ["telephony in lean core", "destructive voice execution", "external provider leakage"],
        "reason": "Voice should create typed plans and spoken summaries; it should not execute raw ssh/curl from transcription."
    }))
}



fn real_cyber_lean_stack_plan(args: &[Value]) -> Result<Value> {
    let goal = args.first().and_then(Value::as_str).unwrap_or("lean cyber stack audit");
    Ok(tool_bundle_payload("cyber_lean_stack", goal, "nuclei/httpx/subfinder/katana/gitleaks/trufflehog/osv/syft/grype/wpscan/semgrep/bandit/pip-audit/eslint/npm audit"))
}

fn real_website_active_audit_plan(args: &[Value]) -> Result<Value> {
    let goal = args.first().and_then(Value::as_str).unwrap_or("owned website active audit");
    Ok(tool_bundle_payload("website_active_audit", goal, "ZAP baseline/Nuclei/Wapiti/Nikto/sqlmap safe/httpx/Katana"))
}

fn real_api_fuzz_contract_plan(args: &[Value]) -> Result<Value> {
    let goal = args.first().and_then(Value::as_str).unwrap_or("owned API fuzz and contract plan");
    Ok(tool_bundle_payload("api_fuzz_contract", goal, "Schemathesis/Dredd/RESTler/OpenAPI generation checks"))
}

fn real_runtime_defense_plan(args: &[Value]) -> Result<Value> {
    let goal = args.first().and_then(Value::as_str).unwrap_or("runtime defense posture audit");
    Ok(tool_bundle_payload("runtime_defense_audit", goal, "Wazuh/Falco/osquery/Suricata/Zeek/CrowdSec/Fail2Ban read-only checks"))
}

fn real_waf_audit_plan(args: &[Value]) -> Result<Value> {
    let goal = args.first().and_then(Value::as_str).unwrap_or("WAF config validation audit");
    Ok(tool_bundle_payload("waf_audit", goal, "ModSecurity/OWASP CRS/Coraza validation"))
}

fn real_wordpress_audit_plan(args: &[Value]) -> Result<Value> {
    let goal = args.first().and_then(Value::as_str).unwrap_or("owned WordPress security audit");
    Ok(tool_bundle_payload("wordpress_audit", goal, "WPScan/Nikto/Nuclei/ZAP/Gitleaks"))
}

fn tool_bundle_payload(bundle: &str, goal: &str, tools: &str) -> Value {
    json!({
        "kind": "realOssToolBundlePlan",
        "version": "oss-tool-runtime-v72",
        "bundle": clean(bundle),
        "goal": clean(goal),
        "tools": tools,
        "safety": "backend-owned typed plan; dry-run/check mode first; active scans require owned-target env gates and approval; no secrets sent to AI"
    })
}

fn real_oss_review(_args: &[Value]) -> Result<Value> {
    Ok(json!({
        "kind": "realOssToolRuntime",
        "version": "oss-tool-runtime-v71",
        "tools": [
            "semgrep", "opengrep", "codeql", "gitleaks", "trufflehog", "detect-secrets", "ggshield",
            "osv-scanner", "syft", "grype", "trivy", "dependency-check", "cdxgen", "dependency-track",
            "ruff", "mypy", "bandit", "pysa", "pip-audit", "eslint", "eslint-security", "njsscan", "bearer", "npm-audit", "pnpm-audit", "typescript",
            "next-codemod", "ast-grep", "jscodeshift", "datamodel-codegen",
            "openapi-generator", "openapi-typescript", "playwright", "schemathesis", "restler", "dredd",
            "zap-baseline", "nuclei", "wapiti", "nikto", "sqlmap", "httpx", "katana", "subfinder", "amass",
            "ffuf", "feroxbuster", "gobuster", "naabu", "wazuh", "falco", "osquery", "suricata", "zeek",
            "crowdsec", "fail2ban", "modsecurity", "owasp-crs", "coraza", "wpscan", "cargo-check", "cargo-clippy", "cargo-fmt"
        ],
        "contract": "IDE requests plans and displays artifacts; backend owns execution policy and approval gates."
    }))
}

fn real_security_audit_plan(args: &[Value]) -> Result<Value> {
    let goal = args.first().and_then(Value::as_str).unwrap_or("safe security audit");
    Ok(json!({
        "kind": "ossBundlePlanPreview",
        "bundle": "security_audit",
        "goal": clean(goal),
        "tools": ["semgrep", "codeql", "gitleaks"],
        "artifacts": [".macrocoder/artifacts/semgrep.json", ".macrocoder/artifacts/codeql.sarif", ".macrocoder/artifacts/gitleaks.json"],
        "risk": "high",
        "approvalRequired": true
    }))
}

fn real_python_audit_plan(args: &[Value]) -> Result<Value> {
    let goal = args.first().and_then(Value::as_str).unwrap_or("python fastapi audit");
    Ok(json!({
        "kind": "ossBundlePlanPreview",
        "bundle": "python_audit",
        "goal": clean(goal),
        "tools": ["ruff", "mypy", "bandit", "pip-audit", "semgrep", "osv-scanner"],
        "artifacts": [".macrocoder/artifacts/ruff.json", ".macrocoder/artifacts/bandit.json", ".macrocoder/artifacts/pip-audit.json", ".macrocoder/artifacts/osv.json"],
        "risk": "medium",
        "approvalRequired": true
    }))
}

fn real_nextjs_audit_plan(args: &[Value]) -> Result<Value> {
    let goal = args.first().and_then(Value::as_str).unwrap_or("nextjs audit and migration plan");
    Ok(json!({
        "kind": "ossBundlePlanPreview",
        "bundle": "nextjs_audit",
        "goal": clean(goal),
        "tools": ["eslint", "typescript", "next-codemod", "semgrep", "osv-scanner", "playwright"],
        "artifacts": [".macrocoder/artifacts/eslint.json", ".macrocoder/artifacts/semgrep.json", ".macrocoder/artifacts/osv.json", ".macrocoder/artifacts/playwright.json"],
        "risk": "medium",
        "approvalRequired": true
    }))
}

fn status_from(envelope: &Value) -> Value {
    let risk = risk_of(envelope);
    json!({
        "title": format!("{} / {}", label_of(envelope, "primaryRole"), label_of(envelope, "dominantArchetype")),
        "detail": format!("{} risk · {} scope", risk, label_of(envelope, "fractalScope")),
        "risk": risk,
        "approvalRequired": envelope.get("approvalRequired").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn terminal_action_hints(envelope: &Value) -> Value {
    let hints = envelope
        .get("terminalActions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|a| a.get("commandHint").and_then(Value::as_str))
        .take(64)
        .map(|s| Value::String(clean(s)))
        .collect::<Vec<_>>();
    Value::Array(hints)
}

fn risk_of(envelope: &Value) -> String {
    clean(envelope.get("risk").and_then(Value::as_str).unwrap_or("info")).to_ascii_lowercase()
}

fn label_of(envelope: &Value, key: &str) -> String {
    clean(envelope.get(key).and_then(Value::as_str).unwrap_or("unknown"))
}

fn clean(input: &str) -> String {
    input.chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).take(160).collect::<String>().trim().to_string()
}

fn redact(input: &str) -> String {
    input
        .split_whitespace()
        .map(|token| {
            let lower = token.to_ascii_lowercase();
            if lower.contains("token") || lower.contains("secret") || lower.contains("password") || lower.starts_with("sk-") || lower.starts_with("ghp_") {
                "[REDACTED]".to_string()
            } else {
                clean(token)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_concept_commands()  -> Result<(), Box<dyn std::error::Error>> {
        let mut registry = CommandRegistry::new();
        register_concept_commands(&mut registry);
        assert!(registry.has("macrocoder.concept.preview"));
        assert!(registry.has("macrocoder.security.overlay"));
    
        Ok(())}

    #[test]
    fn diagnostics_redact_security_notes()  -> Result<(), Box<dyn std::error::Error>> {
        let result = concept_diagnostics(&[json!({
            "risk": "critical",
            "securityNotes": ["secret sk-test should not leak"]
        })])?;
        let text = result.to_string();
        assert!(text.contains("[REDACTED]"));
        assert!(!text.contains("sk-test"));
    
        Ok(())}
}


fn platform_v80_status(_args: &[Value]) -> Result<Value> {
    Ok(json!({
        "kind": "platformV80Status",
        "layers": [
            {"version":"v75", "name":"artifact store + normalized findings"},
            {"version":"v76", "name":"local backend-terminal RPC"},
            {"version":"v77", "name":"controlled execution adapter"},
            {"version":"v78", "name":"client/server scope policy"},
            {"version":"v79", "name":"IDE panels"},
            {"version":"v80", "name":"DeepLearn outcome loop"}
        ]
    }))
}

fn artifact_index_panel(_args: &[Value]) -> Result<Value> {
    Ok(json!({
        "kind": "artifactIndexPanel",
        "root": ".macrocoder/artifacts",
        "index": ".macrocoder/artifacts/index.json",
        "findingShape": "tool/rule/severity/target/file/span/fingerprint/fix_hint/artifact_ref/concept_zones"
    }))
}

fn deeplearn_outcomes_panel(_args: &[Value]) -> Result<Value> {
    Ok(json!({
        "kind": "deeplearnOutcomesPanel",
        "rule": "DeepLearn recommends and predicts; it does not own mutation",
        "inputs": ["tool findings", "compile errors", "patch previews", "tests", "deploys", "rollbacks", "approvals"],
        "outputs": ["recommended agent", "model route", "next action", "confidence", "reasons"]
    }))
}
