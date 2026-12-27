//! Projection definitions, selectors, results, and renderers for HigherGraphen.

pub mod ai_agent;
pub mod budgeted;
mod correspondence;
mod loss_metrics;

pub use ai_agent::*;
pub use budgeted::*;

pub use correspondence::{
    explain_correspondence, project_correspondence, render_correspondence_projection_markdown,
    CorrespondenceExplanation, CorrespondenceProjection, GluingExplanation,
    CORRESPONDENCE_EXPLANATION_SCHEMA, CORRESPONDENCE_PROJECTION_SCHEMA,
};
pub use loss_metrics::{
    measure_projection_loss, ProjectionAmbiguityReport, ProjectionCollapsedSourceGroup,
    ProjectionLossMetric, ProjectionLossMetricKind, ProjectionLossObstruction,
    ProjectionLossReport, ProjectionSourceCardinalityBasis,
};

use higher_graphen_core::{CoreError, Id, Result, Severity};
use serde::{Deserialize, Deserializer, Serialize};

/// Target consumer for a projected view.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionAudience {
    /// A human reader.
    Human,
    /// A general AI model.
    Ai,
    /// An AI agent consuming source-stable records.
    AiAgent,
    /// An audit or traceability consumer.
    Audit,
    /// A software developer.
    Developer,
    /// An architecture or design reviewer.
    Architect,
    /// An executive or strategy stakeholder.
    Executive,
    /// An operations or reliability stakeholder.
    Operator,
    /// Another system consuming projection data.
    ExternalSystem,
}

/// Intended use of a projected view.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionPurpose {
    /// Explain selected structure.
    Explanation,
    /// Produce a report.
    Report,
    /// Produce dashboard-ready data without UI concerns.
    Dashboard,
    /// Produce an action plan.
    ActionPlan,
    /// Support a review workflow.
    Review,
    /// Return selected query results.
    QueryResult,
    /// Produce data for an API layer without encoding transport details.
    ApiResponse,
}

/// Transport-neutral output shape for a projection.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OutputSchema {
    /// Unstructured text output.
    Text,
    /// Sectioned output.
    Sections {
        /// Stable section names expected in the output.
        section_names: Vec<String>,
    },
    /// Tabular output.
    Table {
        /// Stable column names expected in each row.
        columns: Vec<String>,
    },
    /// Key-value output.
    KeyValue {
        /// Stable keys expected in the output.
        keys: Vec<String>,
    },
    /// Downstream-owned schema name and fields.
    Custom {
        /// Stable schema name.
        name: String,
        /// Stable field names in the custom schema.
        fields: Vec<String>,
    },
}

impl OutputSchema {
    /// Creates a text output schema.
    pub fn text() -> Self {
        Self::Text
    }

    /// Creates a sectioned output schema with non-empty section names.
    pub fn sections<I, S>(section_names: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Ok(Self::Sections {
            section_names: collect_non_empty_texts(section_names, "section_names")?,
        })
    }

    /// Creates a tabular output schema with non-empty column names.
    pub fn table<I, S>(columns: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Ok(Self::Table {
            columns: collect_non_empty_texts(columns, "columns")?,
        })
    }

    /// Creates a key-value output schema with non-empty keys.
    pub fn key_value<I, S>(keys: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Ok(Self::KeyValue {
            keys: collect_non_empty_texts(keys, "keys")?,
        })
    }

    /// Creates a custom output schema with a non-empty name and field list.
    pub fn custom<I, S>(name: impl Into<String>, fields: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Ok(Self::Custom {
            name: normalized_text(name, "name")?,
            fields: collect_non_empty_texts(fields, "fields")?,
        })
    }
}

/// Declared information loss caused by a projection.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InformationLoss {
    /// Human-readable description of what was omitted, summarized, or simplified.
    pub description: String,
    /// Source structure identifiers affected by this loss declaration.
    pub source_ids: Vec<Id>,
}

impl InformationLoss {
    /// Creates a loss declaration with explicit source identifiers.
    pub fn declared<I>(description: impl Into<String>, source_ids: I) -> Result<Self>
    where
        I: IntoIterator<Item = Id>,
    {
        Ok(Self {
            description: normalized_text(description, "description")?,
            source_ids: collect_non_empty_ids(source_ids, "source_ids")?,
        })
    }

    /// Returns the source identifiers affected by this loss declaration.
    pub fn source_ids(&self) -> &[Id] {
        &self.source_ids
    }
}

/// Transport-neutral renderer category used to produce projection output.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RendererKind {
    /// Plain text renderer.
    PlainText,
    /// Markdown renderer.
    Markdown,
    /// Table renderer.
    Table,
    /// Structured data renderer.
    Structured,
    /// Downstream-owned renderer.
    Custom(String),
}

impl RendererKind {
    /// Creates a custom renderer kind with a non-empty name.
    pub fn custom(name: impl Into<String>) -> Result<Self> {
        Ok(Self::Custom(normalized_text(name, "name")?))
    }
}

/// Selector describing which source structures a projection reads.
#[derive(Clone, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectionSelector {
    /// Selected cell identifiers. Empty means no cell-id filter.
    pub cell_ids: Vec<Id>,
    /// Selected cell type identifiers. Empty means no cell-type filter.
    pub cell_type_ids: Vec<Id>,
    /// Selected obstruction identifiers. Empty means no obstruction-id filter.
    pub obstruction_ids: Vec<Id>,
    /// Selected obstruction type identifiers. Empty means no obstruction-type filter.
    pub obstruction_type_ids: Vec<Id>,
    /// Selected context identifiers. Empty means no context filter.
    pub context_ids: Vec<Id>,
    /// Minimum severity for selected structures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_severity: Option<Severity>,
}

impl ProjectionSelector {
    /// Creates a selector with no filters.
    pub fn all() -> Self {
        Self::default()
    }

    /// Returns this selector with explicit cell identifiers.
    pub fn with_cell_ids<I>(mut self, cell_ids: I) -> Self
    where
        I: IntoIterator<Item = Id>,
    {
        self.cell_ids = cell_ids.into_iter().collect();
        self
    }

    /// Returns this selector with explicit cell type identifiers.
    pub fn with_cell_type_ids<I>(mut self, cell_type_ids: I) -> Self
    where
        I: IntoIterator<Item = Id>,
    {
        self.cell_type_ids = cell_type_ids.into_iter().collect();
        self
    }

    /// Returns this selector with explicit obstruction identifiers.
    pub fn with_obstruction_ids<I>(mut self, obstruction_ids: I) -> Self
    where
        I: IntoIterator<Item = Id>,
    {
        self.obstruction_ids = obstruction_ids.into_iter().collect();
        self
    }

    /// Returns this selector with explicit obstruction type identifiers.
    pub fn with_obstruction_type_ids<I>(mut self, obstruction_type_ids: I) -> Self
    where
        I: IntoIterator<Item = Id>,
    {
        self.obstruction_type_ids = obstruction_type_ids.into_iter().collect();
        self
    }

    /// Returns this selector with explicit context identifiers.
    pub fn with_context_ids<I>(mut self, context_ids: I) -> Self
    where
        I: IntoIterator<Item = Id>,
    {
        self.context_ids = context_ids.into_iter().collect();
        self
    }

    /// Returns this selector with a minimum severity filter.
    pub fn with_min_severity(mut self, min_severity: Severity) -> Self {
        self.min_severity = Some(min_severity);
        self
    }
}

/// Projection definition connecting source structure to an audience-specific view.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Projection {
    /// Projection identifier.
    pub id: Id,
    /// Source space identifier.
    pub source_space_id: Id,
    /// Human-readable projection name.
    pub name: String,
    /// Target audience.
    pub audience: ProjectionAudience,
    /// Projection purpose.
    pub purpose: ProjectionPurpose,
    /// Source structure selector.
    pub input_selector: ProjectionSelector,
    /// Expected output shape.
    pub output_schema: OutputSchema,
    /// Declared information loss for this projection.
    pub information_loss: Vec<InformationLoss>,
    /// Optional transport-neutral renderer choice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renderer: Option<RendererKind>,
}

impl Projection {
    /// Creates a projection with explicit information-loss declarations.
    #[allow(clippy::too_many_arguments)]
    pub fn new<I>(
        id: Id,
        source_space_id: Id,
        name: impl Into<String>,
        audience: ProjectionAudience,
        purpose: ProjectionPurpose,
        input_selector: ProjectionSelector,
        output_schema: OutputSchema,
        information_loss: I,
    ) -> Result<Self>
    where
        I: IntoIterator<Item = InformationLoss>,
    {
        Ok(Self {
            id,
            source_space_id,
            name: normalized_text(name, "name")?,
            audience,
            purpose,
            input_selector,
            output_schema,
            information_loss: collect_non_empty_information_loss(information_loss)?,
            renderer: None,
        })
    }

    /// Returns this projection with a renderer choice.
    pub fn with_renderer(mut self, renderer: RendererKind) -> Self {
        self.renderer = Some(renderer);
        self
    }

    /// Returns the declared information-loss entries.
    pub fn information_loss(&self) -> &[InformationLoss] {
        &self.information_loss
    }
}

/// Transport-neutral projected output.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProjectionOutput {
    /// Plain text output.
    Text {
        /// Rendered text.
        text: String,
    },
    /// Sectioned output.
    Sections {
        /// Rendered sections.
        sections: Vec<ProjectionSection>,
    },
    /// Tabular output.
    Table {
        /// Stable column names.
        columns: Vec<String>,
        /// Rendered rows aligned to `columns`.
        rows: Vec<Vec<String>>,
    },
    /// Key-value output.
    KeyValue {
        /// Rendered entries.
        entries: Vec<ProjectionEntry>,
    },
}

impl ProjectionOutput {
    /// Creates plain text output.
    pub fn text(text: impl Into<String>) -> Result<Self> {
        Ok(Self::Text {
            text: normalized_text(text, "text")?,
        })
    }

    /// Creates sectioned output.
    pub fn sections<I>(sections: I) -> Result<Self>
    where
        I: IntoIterator<Item = ProjectionSection>,
    {
        Ok(Self::Sections {
            sections: sections.into_iter().collect(),
        })
    }

    /// Creates table output.
    pub fn table<I, S>(columns: I, rows: Vec<Vec<String>>) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let columns = collect_non_empty_texts(columns, "columns")?;
        for row in &rows {
            if row.len() != columns.len() {
                return Err(malformed_field(
                    "rows",
                    "each row must have the same number of values as columns",
                ));
            }
        }

        Ok(Self::Table { columns, rows })
    }

    /// Creates key-value output.
    pub fn key_value<I>(entries: I) -> Result<Self>
    where
        I: IntoIterator<Item = ProjectionEntry>,
    {
        Ok(Self::KeyValue {
            entries: entries.into_iter().collect(),
        })
    }
}

/// A section in a projected output.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectionSection {
    /// Section title.
    pub title: String,
    /// Section body.
    pub body: String,
    /// Source identifiers represented by this section.
    pub source_ids: Vec<Id>,
}

impl ProjectionSection {
    /// Creates a section with explicit source identifiers.
    pub fn new<I>(title: impl Into<String>, body: impl Into<String>, source_ids: I) -> Result<Self>
    where
        I: IntoIterator<Item = Id>,
    {
        Ok(Self {
            title: normalized_text(title, "title")?,
            body: normalized_text(body, "body")?,
            source_ids: source_ids.into_iter().collect(),
        })
    }

    /// Returns the source identifiers represented by this section.
    pub fn source_ids(&self) -> &[Id] {
        &self.source_ids
    }
}

/// A key-value entry in a projected output.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectionEntry {
    /// Entry key.
    pub key: String,
    /// Entry value.
    pub value: String,
    /// Source identifiers represented by this entry.
    pub source_ids: Vec<Id>,
}

impl ProjectionEntry {
    /// Creates an entry with explicit source identifiers.
    pub fn new<I>(key: impl Into<String>, value: impl Into<String>, source_ids: I) -> Result<Self>
    where
        I: IntoIterator<Item = Id>,
    {
        Ok(Self {
            key: normalized_text(key, "key")?,
            value: normalized_text(value, "value")?,
            source_ids: source_ids.into_iter().collect(),
        })
    }

    /// Returns the source identifiers represented by this entry.
    pub fn source_ids(&self) -> &[Id] {
        &self.source_ids
    }
}

/// Result of applying a projection.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectionResult {
    /// Projection identifier used to produce this result.
    projection_id: Id,
    /// Target audience copied from the projection definition.
    audience: ProjectionAudience,
    /// Purpose copied from the projection definition.
    purpose: ProjectionPurpose,
    /// Output schema used for this result.
    output_schema: OutputSchema,
    /// Renderer used to produce the output.
    renderer: RendererKind,
    /// Transport-neutral rendered output.
    output: ProjectionOutput,
    /// Source identifiers actually represented in the output.
    source_ids: Vec<Id>,
    /// Information-loss declarations that apply to the output.
    information_loss: Vec<InformationLoss>,
}

impl ProjectionResult {
    /// Creates a result with explicit source identifiers and information loss.
    #[allow(clippy::too_many_arguments)]
    pub fn new<I, L>(
        projection_id: Id,
        audience: ProjectionAudience,
        purpose: ProjectionPurpose,
        output_schema: OutputSchema,
        renderer: RendererKind,
        output: ProjectionOutput,
        source_ids: I,
        information_loss: L,
    ) -> Result<Self>
    where
        I: IntoIterator<Item = Id>,
        L: IntoIterator<Item = InformationLoss>,
    {
        ensure_output_matches_schema(&output_schema, &output)?;

        Ok(Self {
            projection_id,
            audience,
            purpose,
            output_schema,
            renderer,
            output,
            source_ids: collect_non_empty_ids(source_ids, "source_ids")?,
            information_loss: collect_non_empty_information_loss(information_loss)?,
        })
    }

    /// Creates a result from a projection while still requiring explicit trace data.
    pub fn from_projection<I, L>(
        projection: &Projection,
        renderer: RendererKind,
        output: ProjectionOutput,
        source_ids: I,
        information_loss: L,
    ) -> Result<Self>
    where
        I: IntoIterator<Item = Id>,
        L: IntoIterator<Item = InformationLoss>,
    {
        Self::new(
            projection.id.clone(),
            projection.audience,
            projection.purpose,
            projection.output_schema.clone(),
            renderer,
            output,
            source_ids,
            information_loss,
        )
    }

    /// Returns the source identifiers actually represented in the output.
    pub fn source_ids(&self) -> &[Id] {
        &self.source_ids
    }

    /// Returns the information-loss declarations that apply to the output.
    pub fn information_loss(&self) -> &[InformationLoss] {
        &self.information_loss
    }

    /// Returns the projection identifier used to produce this result.
    #[must_use]
    pub fn projection_id(&self) -> &Id {
        &self.projection_id
    }

    /// Returns the target audience copied from the projection definition.
    #[must_use]
    pub fn audience(&self) -> ProjectionAudience {
        self.audience
    }

    /// Returns the purpose copied from the projection definition.
    #[must_use]
    pub fn purpose(&self) -> ProjectionPurpose {
        self.purpose
    }

    /// Returns the output schema used for this result.
    #[must_use]
    pub fn output_schema(&self) -> &OutputSchema {
        &self.output_schema
    }

    /// Returns the renderer used to produce the output.
    #[must_use]
    pub fn renderer(&self) -> &RendererKind {
        &self.renderer
    }

    /// Returns the rendered output.
    #[must_use]
    pub fn output(&self) -> &ProjectionOutput {
        &self.output
    }
}

impl<'de> Deserialize<'de> for ProjectionResult {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            projection_id: Id,
            audience: ProjectionAudience,
            purpose: ProjectionPurpose,
            output_schema: OutputSchema,
            renderer: RendererKind,
            output: ProjectionOutput,
            source_ids: Vec<Id>,
            information_loss: Vec<InformationLoss>,
        }

        let wire = Wire::deserialize(deserializer)?;
        Self::new(
            wire.projection_id,
            wire.audience,
            wire.purpose,
            wire.output_schema,
            wire.renderer,
            wire.output,
            wire.source_ids,
            wire.information_loss,
        )
        .map_err(serde::de::Error::custom)
    }
}

fn ensure_output_matches_schema(
    output_schema: &OutputSchema,
    output: &ProjectionOutput,
) -> Result<()> {
    match (output_schema, output) {
        (OutputSchema::Text, ProjectionOutput::Text { .. }) => Ok(()),
        (OutputSchema::Sections { section_names }, ProjectionOutput::Sections { sections }) => {
            if section_titles_match(section_names, sections) {
                Ok(())
            } else {
                Err(malformed_field(
                    "output",
                    "section output titles must match output_schema.section_names",
                ))
            }
        }
        (
            OutputSchema::Table { columns },
            ProjectionOutput::Table {
                columns: output_columns,
                ..
            },
        ) => {
            if output_columns == columns {
                Ok(())
            } else {
                Err(malformed_field(
                    "output",
                    "table output columns must match output_schema.columns",
                ))
            }
        }
        (OutputSchema::KeyValue { keys }, ProjectionOutput::KeyValue { entries }) => {
            if entry_keys_match(keys, entries) {
                Ok(())
            } else {
                Err(malformed_field(
                    "output",
                    "key-value output keys must match output_schema.keys",
                ))
            }
        }
        (OutputSchema::Custom { fields, .. }, ProjectionOutput::KeyValue { entries }) => {
            if entry_keys_match(fields, entries) {
                Ok(())
            } else {
                Err(malformed_field(
                    "output",
                    "custom output keys must match output_schema.fields",
                ))
            }
        }
        _ => Err(malformed_field(
            "output",
            "projection output kind must match output_schema kind",
        )),
    }
}

fn section_titles_match(section_names: &[String], sections: &[ProjectionSection]) -> bool {
    sections.is_empty()
        || sections
            .iter()
            .map(|section| section.title.as_str())
            .eq(section_names.iter().map(String::as_str))
}

fn entry_keys_match(keys: &[String], entries: &[ProjectionEntry]) -> bool {
    entries.is_empty()
        || entries
            .iter()
            .map(|entry| entry.key.as_str())
            .eq(keys.iter().map(String::as_str))
}

fn normalized_text(value: impl Into<String>, field: &'static str) -> Result<String> {
    let raw = value.into();
    let normalized = raw.trim().to_owned();

    if normalized.is_empty() {
        return Err(malformed_field(
            field,
            "value must not be empty after trimming",
        ));
    }

    Ok(normalized)
}

fn collect_non_empty_texts<I, S>(values: I, field: &'static str) -> Result<Vec<String>>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let texts = values
        .into_iter()
        .map(|value| normalized_text(value, field))
        .collect::<Result<Vec<_>>>()?;

    if texts.is_empty() {
        return Err(malformed_field(field, "at least one value is required"));
    }

    Ok(texts)
}

fn collect_non_empty_ids<I>(ids: I, field: &'static str) -> Result<Vec<Id>>
where
    I: IntoIterator<Item = Id>,
{
    let ids = ids.into_iter().collect::<Vec<_>>();

    if ids.is_empty() {
        return Err(malformed_field(field, "at least one id is required"));
    }

    Ok(ids)
}

fn collect_non_empty_items<I, T>(items: I, field: &'static str) -> Result<Vec<T>>
where
    I: IntoIterator<Item = T>,
{
    let items = items.into_iter().collect::<Vec<_>>();

    if items.is_empty() {
        return Err(malformed_field(field, "at least one value is required"));
    }

    Ok(items)
}

fn collect_non_empty_information_loss<I>(information_loss: I) -> Result<Vec<InformationLoss>>
where
    I: IntoIterator<Item = InformationLoss>,
{
    collect_non_empty_items(information_loss, "information_loss")
}

fn malformed_field(field: impl Into<String>, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.into(),
        reason: reason.into(),
    }
}

#[cfg(test)]
mod tests;
