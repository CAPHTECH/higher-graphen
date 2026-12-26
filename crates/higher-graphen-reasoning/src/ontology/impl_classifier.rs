//! Volatile BoDD Phase B implementation for the polynomial-time `EL_bot` classifier.

use super::impl_justify::minimize_justification;
use super::spec::{
    make_ontology_obstruction, ontology_error, ABoxAssertion, ABoxConflict, ElClassifier,
    ElOntology, JustificationWitness, OntologyOptions, OntologyReport, TBoxAxiom, TBoxAxiomKind,
};
use crate::obstruction::Obstruction;
use higher_graphen_core::{Id, Result};
use std::collections::{BTreeMap, BTreeSet};

/// Default deterministic polynomial-time `EL_bot` description logic classifier.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultElClassifier;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Node {
    Concept(Id),
    Individual(Id),
}

struct CompletionState {
    concepts: BTreeSet<Id>,
    individuals: BTreeSet<Id>,
    subsumptions: BTreeMap<Node, BTreeSet<Id>>,
    roles: BTreeMap<Id, BTreeSet<(Node, Node)>>,
    unsat: BTreeSet<Node>,
    steps: usize,
    truncated: bool,
    max_steps: usize,
    stop_on: Option<Node>,
}

impl CompletionState {
    fn new(
        concepts: BTreeSet<Id>,
        individuals: BTreeSet<Id>,
        max_steps: usize,
        stop_on: Option<Node>,
    ) -> Self {
        Self {
            concepts,
            individuals,
            subsumptions: BTreeMap::new(),
            roles: BTreeMap::new(),
            unsat: BTreeSet::new(),
            steps: 0,
            truncated: false,
            max_steps,
            stop_on,
        }
    }

    fn hit_stop(&self) -> bool {
        if self.truncated {
            return true;
        }
        self.stop_on
            .as_ref()
            .is_some_and(|target| self.unsat.contains(target))
    }

    fn charge_step(&mut self) -> bool {
        if self.steps >= self.max_steps {
            self.truncated = true;
            return false;
        }
        self.steps += 1;
        true
    }

    fn insert_concept(&mut self, node: Node, concept: Id) -> bool {
        if self
            .subsumptions
            .get(&node)
            .is_some_and(|set| set.contains(&concept))
        {
            return false;
        }
        if !self.charge_step() {
            return false;
        }
        self.subsumptions.entry(node).or_default().insert(concept);
        true
    }

    fn insert_role_pair(&mut self, role: Id, src: Node, dst: Node) -> bool {
        let pair = (src, dst);
        if self.roles.get(&role).is_some_and(|set| set.contains(&pair)) {
            return false;
        }
        if !self.charge_step() {
            return false;
        }
        self.roles.entry(role).or_default().insert(pair);
        true
    }

    fn mark_unsat(&mut self, node: Node) -> bool {
        if self.unsat.contains(&node) {
            return false;
        }
        if !self.charge_step() {
            return false;
        }
        self.unsat.insert(node);
        true
    }

    fn init_reflexive(&mut self) {
        let concepts = self.concepts.clone();
        for c in concepts {
            self.subsumptions
                .entry(Node::Concept(c.clone()))
                .or_default()
                .insert(c);
        }
    }

    fn init_abox(&mut self, abox: &[&ABoxAssertion]) {
        for assertion in abox {
            self.seed_assertion(assertion);
        }
    }

    fn seed_assertion(&mut self, assertion: &ABoxAssertion) {
        match assertion {
            ABoxAssertion::ConceptAssertion {
                individual,
                concept,
                ..
            } => {
                self.subsumptions
                    .entry(Node::Individual(individual.clone()))
                    .or_default()
                    .insert(concept.clone());
            }
            ABoxAssertion::RoleAssertion {
                role,
                subject,
                object,
                ..
            } => {
                let pair = (
                    Node::Individual(subject.clone()),
                    Node::Individual(object.clone()),
                );
                self.roles.entry(role.clone()).or_default().insert(pair);
            }
        }
    }

    fn run_rules(&mut self, tbox: &[&TBoxAxiom]) {
        loop {
            let mut changed = false;
            for axiom in tbox {
                if self.hit_stop() {
                    return;
                }
                changed |= self.apply_axiom(&axiom.kind);
            }
            if !self.hit_stop() {
                changed |= self.propagate_bottom_existentials();
            }
            if !changed || self.hit_stop() {
                return;
            }
        }
    }

    fn propagate_bottom_existentials(&mut self) -> bool {
        // EL_bot rule: (X, Y) in R(r) and Y in ⊥ implies X in ⊥.
        let mut to_mark = Vec::new();
        for pairs in self.roles.values() {
            for (src, dst) in pairs {
                if self.unsat.contains(dst) && !self.unsat.contains(src) {
                    to_mark.push(src.clone());
                }
            }
        }
        let mut changed = false;
        for node in to_mark {
            if self.hit_stop() {
                return changed;
            }
            changed |= self.mark_unsat(node);
        }
        changed
    }

    fn apply_axiom(&mut self, kind: &TBoxAxiomKind) -> bool {
        match kind {
            TBoxAxiomKind::SubClassOf { sub, sup } => self.apply_cr1(sub, sup),
            TBoxAxiomKind::ConjunctionSubClassOf { left, right, sup } => {
                self.apply_cr2(left, right, sup)
            }
            TBoxAxiomKind::SubClassOfExists { sub, role, filler } => {
                self.apply_cr3(sub, role, filler)
            }
            TBoxAxiomKind::ExistsSubClassOf { role, filler, sup } => {
                self.apply_cr4(role, filler, sup)
            }
            TBoxAxiomKind::RoleInclusion { sub_role, sup_role } => {
                self.apply_cr5(sub_role, sup_role)
            }
            TBoxAxiomKind::Disjoint { left, right } => self.apply_cr6(left, right),
        }
    }

    fn nodes_with(&self, concept: &Id) -> Vec<Node> {
        self.subsumptions
            .iter()
            .filter(|(_, set)| set.contains(concept))
            .map(|(node, _)| node.clone())
            .collect()
    }

    fn apply_cr1(&mut self, sub: &Id, sup: &Id) -> bool {
        let mut changed = false;
        for node in self.nodes_with(sub) {
            if self.hit_stop() {
                return changed;
            }
            changed |= self.insert_concept(node, sup.clone());
        }
        changed
    }

    fn apply_cr2(&mut self, left: &Id, right: &Id, sup: &Id) -> bool {
        let nodes: Vec<Node> = self
            .subsumptions
            .iter()
            .filter(|(_, set)| set.contains(left) && set.contains(right))
            .map(|(node, _)| node.clone())
            .collect();
        let mut changed = false;
        for node in nodes {
            if self.hit_stop() {
                return changed;
            }
            changed |= self.insert_concept(node, sup.clone());
        }
        changed
    }

    fn apply_cr3(&mut self, sub: &Id, role: &Id, filler: &Id) -> bool {
        let mut changed = false;
        for node in self.nodes_with(sub) {
            if self.hit_stop() {
                return changed;
            }
            changed |= self.insert_role_pair(role.clone(), node, Node::Concept(filler.clone()));
        }
        changed
    }

    fn apply_cr4(&mut self, role: &Id, filler: &Id, sup: &Id) -> bool {
        let pairs: Vec<(Node, Node)> = self
            .roles
            .get(role)
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default();
        let mut changed = false;
        for (src, dst) in pairs {
            if self.hit_stop() {
                return changed;
            }
            let has_filler = self
                .subsumptions
                .get(&dst)
                .is_some_and(|set| set.contains(filler));
            if has_filler {
                changed |= self.insert_concept(src, sup.clone());
            }
        }
        changed
    }

    fn apply_cr5(&mut self, sub_role: &Id, sup_role: &Id) -> bool {
        let pairs: Vec<(Node, Node)> = self
            .roles
            .get(sub_role)
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default();
        let mut changed = false;
        for (src, dst) in pairs {
            if self.hit_stop() {
                return changed;
            }
            changed |= self.insert_role_pair(sup_role.clone(), src, dst);
        }
        changed
    }

    fn apply_cr6(&mut self, left: &Id, right: &Id) -> bool {
        let nodes: Vec<Node> = self
            .subsumptions
            .iter()
            .filter(|(_, set)| set.contains(left) && set.contains(right))
            .map(|(node, _)| node.clone())
            .collect();
        let mut changed = false;
        for node in nodes {
            if self.hit_stop() {
                return changed;
            }
            changed |= self.mark_unsat(node);
        }
        changed
    }

    fn concept_subsumptions(&self) -> BTreeMap<Id, BTreeSet<Id>> {
        let mut out = BTreeMap::new();
        for c in &self.concepts {
            let supers = self
                .subsumptions
                .get(&Node::Concept(c.clone()))
                .cloned()
                .unwrap_or_default();
            out.insert(c.clone(), supers);
        }
        out
    }

    fn individual_types(&self) -> BTreeMap<Id, BTreeSet<Id>> {
        let mut out = BTreeMap::new();
        for ind in &self.individuals {
            let types = self
                .subsumptions
                .get(&Node::Individual(ind.clone()))
                .cloned()
                .unwrap_or_default();
            out.insert(ind.clone(), types);
        }
        out
    }
}

fn assertion_id(assertion: &ABoxAssertion) -> &Id {
    match assertion {
        ABoxAssertion::ConceptAssertion { id, .. } | ABoxAssertion::RoleAssertion { id, .. } => id,
    }
}

fn validate_unique_ids(ontology: &ElOntology) -> Result<()> {
    let mut seen = BTreeSet::new();
    for axiom in &ontology.tbox {
        if !seen.insert(&axiom.id) {
            return Err(ontology_error(
                "id",
                format!("duplicate axiom id: {}", axiom.id),
            ));
        }
    }
    for assertion in &ontology.abox {
        let aid = assertion_id(assertion);
        if !seen.insert(aid) {
            return Err(ontology_error(
                "id",
                format!("duplicate assertion id: {aid}"),
            ));
        }
    }
    Ok(())
}

fn collect_tbox_concepts(kind: &TBoxAxiomKind, concepts: &mut BTreeSet<Id>) {
    match kind {
        TBoxAxiomKind::SubClassOf { sub, sup } => {
            concepts.insert(sub.clone());
            concepts.insert(sup.clone());
        }
        TBoxAxiomKind::ConjunctionSubClassOf { left, right, sup } => {
            concepts.insert(left.clone());
            concepts.insert(right.clone());
            concepts.insert(sup.clone());
        }
        TBoxAxiomKind::SubClassOfExists { sub, filler, .. } => {
            concepts.insert(sub.clone());
            concepts.insert(filler.clone());
        }
        TBoxAxiomKind::ExistsSubClassOf { filler, sup, .. } => {
            concepts.insert(filler.clone());
            concepts.insert(sup.clone());
        }
        TBoxAxiomKind::RoleInclusion { .. } => {}
        TBoxAxiomKind::Disjoint { left, right } => {
            concepts.insert(left.clone());
            concepts.insert(right.clone());
        }
    }
}

fn collect_abox_symbols(
    abox: &[&ABoxAssertion],
    concepts: &mut BTreeSet<Id>,
    individuals: &mut BTreeSet<Id>,
) {
    for assertion in abox {
        match assertion {
            ABoxAssertion::ConceptAssertion {
                individual,
                concept,
                ..
            } => {
                individuals.insert(individual.clone());
                concepts.insert(concept.clone());
            }
            ABoxAssertion::RoleAssertion {
                subject, object, ..
            } => {
                individuals.insert(subject.clone());
                individuals.insert(object.clone());
            }
        }
    }
}

fn collect_symbols(tbox: &[&TBoxAxiom], abox: &[&ABoxAssertion]) -> (BTreeSet<Id>, BTreeSet<Id>) {
    let mut concepts = BTreeSet::new();
    let mut individuals = BTreeSet::new();
    for axiom in tbox {
        collect_tbox_concepts(&axiom.kind, &mut concepts);
    }
    collect_abox_symbols(abox, &mut concepts, &mut individuals);
    (concepts, individuals)
}

fn resolve_space_id(ontology: &ElOntology) -> Result<Id> {
    match &ontology.space_id {
        Some(space_id) => Ok(space_id.clone()),
        None => Id::new("ontology/default"),
    }
}

fn subset_conflicts(ontology: &ElOntology, active: &BTreeSet<Id>, target: &Node) -> bool {
    let tbox: Vec<&TBoxAxiom> = ontology
        .tbox
        .iter()
        .filter(|ax| active.contains(&ax.id))
        .collect();
    let abox: Vec<&ABoxAssertion> = ontology
        .abox
        .iter()
        .filter(|a| active.contains(assertion_id(a)))
        .collect();
    let (concepts, individuals) = collect_symbols(&tbox, &abox);
    let mut state = CompletionState::new(concepts, individuals, usize::MAX, Some(target.clone()));
    state.init_reflexive();
    state.init_abox(&abox);
    state.run_rules(&tbox);
    state.unsat.contains(target)
}

fn tbox_id_set(ontology: &ElOntology) -> BTreeSet<Id> {
    ontology.tbox.iter().map(|ax| ax.id.clone()).collect()
}

fn all_id_set(ontology: &ElOntology) -> BTreeSet<Id> {
    let mut ids = tbox_id_set(ontology);
    for assertion in &ontology.abox {
        ids.insert(assertion_id(assertion).clone());
    }
    ids
}

fn split_unsat_nodes(unsat: &BTreeSet<Node>) -> (BTreeSet<Id>, BTreeSet<Id>) {
    let mut concepts = BTreeSet::new();
    let mut individuals = BTreeSet::new();
    for node in unsat {
        match node {
            Node::Concept(id) => {
                concepts.insert(id.clone());
            }
            Node::Individual(id) => {
                individuals.insert(id.clone());
            }
        }
    }
    (concepts, individuals)
}

fn build_unsat_concepts(
    ontology: &ElOntology,
    concepts: &BTreeSet<Id>,
    truncated: bool,
) -> BTreeMap<Id, Option<JustificationWitness>> {
    let tbox_ids = tbox_id_set(ontology);
    let mut out = BTreeMap::new();
    for concept in concepts {
        let witness = if truncated {
            None
        } else {
            let target = Node::Concept(concept.clone());
            let axiom_ids = minimize_justification(&tbox_ids, |subset| {
                subset_conflicts(ontology, subset, &target)
            });
            Some(JustificationWitness { axiom_ids })
        };
        out.insert(concept.clone(), witness);
    }
    out
}

fn build_abox_conflicts(
    ontology: &ElOntology,
    individuals: &BTreeSet<Id>,
    truncated: bool,
) -> Vec<ABoxConflict> {
    let all_ids = all_id_set(ontology);
    let mut out = Vec::new();
    for individual in individuals {
        let justification = if truncated {
            None
        } else {
            let target = Node::Individual(individual.clone());
            let axiom_ids = minimize_justification(&all_ids, |subset| {
                subset_conflicts(ontology, subset, &target)
            });
            Some(JustificationWitness { axiom_ids })
        };
        out.push(ABoxConflict {
            individual: individual.clone(),
            justification,
        });
    }
    out
}

fn build_obstructions(
    space_id: &Id,
    unsat_concepts: &BTreeMap<Id, Option<JustificationWitness>>,
    abox_conflicts: &[ABoxConflict],
    truncated: bool,
    max_steps: usize,
) -> Result<Vec<Obstruction>> {
    let mut out = Vec::new();
    for (idx, (concept, witness)) in unsat_concepts.iter().enumerate() {
        let detail = match witness {
            Some(w) => format!("Justification axioms: {}", w.axiom_ids.len()),
            None => "Justification unavailable (classification truncated)".to_owned(),
        };
        out.push(make_ontology_obstruction(
            Id::new(format!("obs/unsat/{idx}"))?,
            space_id,
            format!("Unsatisfiable concept: {concept}"),
            detail,
        )?);
    }
    for (idx, conflict) in abox_conflicts.iter().enumerate() {
        let detail = match &conflict.justification {
            Some(w) => format!("Justification axioms: {}", w.axiom_ids.len()),
            None => "Justification unavailable (classification truncated)".to_owned(),
        };
        out.push(make_ontology_obstruction(
            Id::new(format!("obs/abox/{idx}"))?,
            space_id,
            format!("ABox inconsistency for individual: {}", conflict.individual),
            detail,
        )?);
    }
    if truncated {
        out.push(make_ontology_obstruction(
            Id::new("obs/truncated")?,
            space_id,
            "Ontology classification truncated",
            format!("Completion stopped at max_steps={max_steps}"),
        )?);
    }
    Ok(out)
}

impl ElClassifier for DefaultElClassifier {
    fn classify(&self, ontology: &ElOntology, options: &OntologyOptions) -> Result<OntologyReport> {
        validate_unique_ids(ontology)?;
        let space_id = resolve_space_id(ontology)?;
        let tbox: Vec<&TBoxAxiom> = ontology.tbox.iter().collect();
        let abox: Vec<&ABoxAssertion> = ontology.abox.iter().collect();
        let (concepts, individuals) = collect_symbols(&tbox, &abox);
        let mut state = CompletionState::new(concepts, individuals, options.max_steps, None);
        state.init_reflexive();
        state.init_abox(&abox);
        state.run_rules(&tbox);

        let (unsat_c, unsat_i) = split_unsat_nodes(&state.unsat);
        let unsatisfiable_concepts = build_unsat_concepts(ontology, &unsat_c, state.truncated);
        let abox_inconsistencies = build_abox_conflicts(ontology, &unsat_i, state.truncated);
        let obstructions = build_obstructions(
            &space_id,
            &unsatisfiable_concepts,
            &abox_inconsistencies,
            state.truncated,
            options.max_steps,
        )?;

        Ok(OntologyReport {
            subsumptions: state.concept_subsumptions(),
            individual_types: state.individual_types(),
            unsatisfiable_concepts,
            abox_inconsistencies,
            steps_executed: state.steps,
            truncated: state.truncated,
            obstructions,
        })
    }
}
