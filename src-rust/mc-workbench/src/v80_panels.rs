//! v79-v80 MacroCoder IDE panel manifest.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct V80Panel {
    pub id: &'static str,
    pub title: &'static str,
    pub source: &'static str,
    pub command: &'static str,
}

pub fn panels() -> Vec<V80Panel> {
    vec![
        V80Panel { id: "concept-envelope", title: "Concept Envelope", source: ".macrocoder/artifacts/concepts/*.json", command: "macrocoder.concept.preview" },
        V80Panel { id: "code-city", title: "Code City", source: ".macrocoder/artifacts/code-city/*.json", command: "macrocoder.city.dashboard" },
        V80Panel { id: "sarif-findings", title: "SARIF Findings", source: ".macrocoder/artifacts/**/*.sarif", command: "macrocoder.tools.sarifPanel" },
        V80Panel { id: "sbom-vulns", title: "SBOM / Vulnerabilities", source: ".macrocoder/artifacts/**/*sbom*.json", command: "macrocoder.tools.sbomPanel" },
        V80Panel { id: "mission-state", title: "Mission State", source: ".macrocoder/artifacts/missions/*.json", command: "macrocoder.mission.panel" },
        V80Panel { id: "approval-queue", title: "Approval Queue", source: ".macrocoder/artifacts/approvals/*.json", command: "macrocoder.security.approvals" },
        V80Panel { id: "client-server-risk", title: "Client / Server Risk", source: ".macrocoder/artifacts/client-scope/*.json", command: "macrocoder.client.riskPanel" },
        V80Panel { id: "deeplearn-outcomes", title: "DeepLearn Outcomes", source: ".macrocoder/artifacts/deeplearn/*.json", command: "macrocoder.deeplearn.outcomes" },
    ]
}
