//! v90 operational IDE panels.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct V90Panel {
    pub id: &'static str,
    pub title: &'static str,
    pub source: &'static str,
}

pub fn panels() -> Vec<V90Panel> {
    vec![
        V90Panel { id: "artifact-index", title: "Artifact Index", source: "backend::artifact_store" },
        V90Panel { id: "concept-envelope", title: "Concept Envelope", source: "backend::concept_work_assets" },
        V90Panel { id: "approval-queue", title: "Approval Queue", source: "backend::approval_gate" },
        V90Panel { id: "mission-timeline", title: "Mission Timeline", source: "backend::mission_runtime" },
        V90Panel { id: "deeplearn-outcomes", title: "DeepLearn Outcomes", source: "backend::deeplearn_outcome_loop" },
    ]
}
