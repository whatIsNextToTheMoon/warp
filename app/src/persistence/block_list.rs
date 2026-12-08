//! Manages how we write to and read from our SQLite database for our AI features.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use diesel::prelude::*;
use diesel::result::Error;
use diesel::sqlite::SqliteConnection;
use itertools::Itertools;
use persistence::model::Block;
use persistence::schema::ai_queries;
use persistence::{model, schema};

use crate::ai::blocklist::{PersistedAIInput, PersistedAIInputType, SerializedBlockListItem};
use crate::app_state::PaneUuid;
use crate::terminal::model::block::{
    MAX_PERSISTED_STYLIZED_OUTPUT_BYTES, SerializedAgentViewVisibility, SerializedBlock,
};

/// Upper bound on how many terminal blocks we persist per session/pane.
///
/// This directly impacts how much terminal output ("console history") can be restored across
/// restarts. The upstream default of 100 blocks is often not enough for users who expect a
/// Tabby-like persistent scrollback experience, so we keep a larger window by default.
///
/// Note: this is still bounded to avoid unbounded SQLite growth.
const MAX_TERMINAL_BLOCKS_TO_PERSIST_PER_SESSION: i64 = 1000;

/// Upper bound on restored stylized output retained for one session/pane.
const MAX_PERSISTED_STYLIZED_OUTPUT_BYTES_PER_SESSION: i64 = 4 * 1024 * 1024;

type PersistedBlocks = HashMap<PaneUuid, Vec<SerializedBlockListItem>>;

/// An AI query read from the SQLite DB.
#[derive(Identifiable, Insertable, Queryable, Selectable)]
#[diesel(table_name = ai_queries)]
#[diesel(primary_key(id))]
pub(super) struct AIQuery {
    pub(super) id: i32,
    pub(super) exchange_id: String,
    pub(super) conversation_id: String,
    pub(super) start_ts: NaiveDateTime,
    pub(super) output_status: String,
    pub(super) input: String,
    pub(super) working_directory: Option<String>,
    pub(super) model_id: String,
    pub(super) coding_model_id: String,

    // Planning model selection is deprecated and unused.
    #[allow(unused)]
    pub(super) planning_model_id: String,
}

impl TryFrom<AIQuery> for PersistedAIInput {
    type Error = anyhow::Error;

    fn try_from(value: AIQuery) -> Result<Self, Self::Error> {
        Ok(Self {
            start_ts: Local.from_utc_datetime(&value.start_ts),
            inputs: serde_json::from_str(&value.input)?,
            exchange_id: value.exchange_id.try_into()?,
            conversation_id: value.conversation_id.try_into()?,
            output_status: serde_json::from_str(&value.output_status)?,
            working_directory: value.working_directory,
            model_id: value.model_id.into(),
            coding_model_id: value.coding_model_id.into(),
        })
    }
}

/// A new AI query to be inserted into the SQLite DB.
#[derive(Insertable, AsChangeset)]
#[diesel(table_name = ai_queries)]
#[diesel(treat_none_as_null = true)]
pub(super) struct NewAIQuery {
    pub(super) exchange_id: String,
    pub(super) conversation_id: String,
    pub(super) start_ts: NaiveDateTime,
    pub(super) output_status: String,
    pub(super) input: String,
    pub(super) working_directory: Option<String>,
    pub(super) model_id: String,
}

impl TryFrom<&PersistedAIInput> for NewAIQuery {
    type Error = anyhow::Error;

    fn try_from(value: &PersistedAIInput) -> Result<Self, Self::Error> {
        Ok(Self {
            start_ts: value.start_ts.naive_utc(),
            input: serde_json::to_string(&value.inputs)?,
            working_directory: value.working_directory.clone(),
            exchange_id: value.exchange_id.to_string(),
            conversation_id: value.conversation_id.to_string(),
            output_status: serde_json::to_string(&value.output_status)?,
            model_id: value.model_id.clone().into(),
        })
    }
}

/// Fixed cap on how many recent AI query rows we read from SQLite at startup for performance
const MAX_AI_QUERIES_READ_LIMIT: i64 = 2000;

/// Maximum number of recent AI queries kept for up-arrow prompt history.
/// TODO(alokedesai): Consider loading all AI queries by paginating the SQL query.
const MAX_AI_QUERIES_FOR_UPARROW: usize = 100;

/// Maximum number of recent AI queries scanned for NLD prompt-history matching.
const MAX_AI_QUERIES_FOR_NLD: usize = 2000;

/// Reads the most recent [`MAX_AI_QUERIES_READ_LIMIT`] AI queries from the `ai_queries` table,
/// oldest-first (ascending by submission).
pub(super) fn read_recent_ai_queries(
    conn: &mut SqliteConnection,
) -> Result<Vec<PersistedAIInput>, diesel::result::Error> {
    Ok(schema::ai_queries::table
        .select(AIQuery::as_select())
        .order_by(schema::ai_queries::columns::start_ts.desc())
        .limit(MAX_AI_QUERIES_READ_LIMIT)
        .load::<AIQuery>(conn)?
        .into_iter()
        .filter_map(|ai_query| PersistedAIInput::try_from(ai_query).ok())
        .rev()
        .collect_vec())
}

/// Selects the up-arrow prompt-history queries from `recent_ai_queries` (ordered oldest-first):
/// the newest [`MAX_AI_QUERIES_FOR_UPARROW`] entries, kept oldest-first. Equivalent to the former
/// `read_ai_queries_for_uparrow_prompt_history` as long as the input holds at least that many of
/// the newest queries.
pub(super) fn process_ai_queries_for_uparrow_prompt(
    mut recent_ai_queries: Vec<PersistedAIInput>,
) -> Vec<PersistedAIInput> {
    let start = recent_ai_queries
        .len()
        .saturating_sub(MAX_AI_QUERIES_FOR_UPARROW);
    recent_ai_queries.split_off(start)
}

/// Extracts NLD prompt-history candidates (prompt text and submission time) from the newest
/// [`MAX_AI_QUERIES_FOR_NLD`] of `recent_ai_queries` (ordered oldest-first)
pub(super) fn process_ai_queries_for_nld_history_match(
    recent_ai_queries: &[PersistedAIInput],
) -> Vec<(String, DateTime<Local>)> {
    let start = recent_ai_queries
        .len()
        .saturating_sub(MAX_AI_QUERIES_FOR_NLD);
    recent_ai_queries[start..]
        .iter()
        .filter_map(|query| {
            let text = query.inputs.first().map(|input| match input {
                PersistedAIInputType::Query { text, .. } => text.clone(),
            })?;
            if text.trim().is_empty() {
                return None;
            }
            Some((text, query.start_ts))
        })
        .collect_vec()
}

const AI_QUERIES_COUNT_LIMIT: i64 = 10_000;

pub(super) fn upsert_ai_query(
    conn: &mut SqliteConnection,
    query: Arc<PersistedAIInput>,
) -> anyhow::Result<()> {
    upsert_ai_query_with_limit(conn, query, AI_QUERIES_COUNT_LIMIT)
}

/// Upserts an AI query while keeping the `ai_queries` table capped at `limit` rows by evicting
/// the oldest queries (FIFO by `id`). Split out from [`upsert_ai_query`] so tests can exercise the
/// eviction path with a small limit instead of inserting `AI_QUERIES_COUNT_LIMIT` rows.
fn upsert_ai_query_with_limit(
    conn: &mut SqliteConnection,
    query: Arc<PersistedAIInput>,
    limit: i64,
) -> anyhow::Result<()> {
    use schema::ai_queries::dsl::*;

    let new_ai_query = NewAIQuery::try_from(query.as_ref())?;

    Ok(conn.transaction::<_, Error, _>(|conn| {
        // Only a genuinely new exchange grows the table.
        let is_new_exchange = ai_queries
            .filter(exchange_id.eq(&new_ai_query.exchange_id))
            .count()
            .first::<i64>(conn)?
            == 0;
        if is_new_exchange {
            let query_count: i64 = ai_queries.count().first(conn)?;
            // add 1 because we are about to insert a new row.
            let diff = query_count - limit + 1;
            if diff > 0 {
                // Find the oldest row to keep and evict everything older (FIFO).
                let last_kept_id: Option<i32> = ai_queries
                    .select(id)
                    .order(id.asc())
                    .offset(diff)
                    .limit(1)
                    .first(conn)
                    .optional()?;
                if let Some(last_kept_id) = last_kept_id {
                    diesel::delete(ai_queries.filter(id.lt(last_kept_id))).execute(conn)?;
                }
            }
        }

        diesel::insert_into(ai_queries)
            .values(&new_ai_query)
            .on_conflict(exchange_id)
            .do_update()
            .set(&new_ai_query)
            .execute(conn)?;

        Ok(())
    })?)
}

/// Deletes persisted blocks whose owning pane no longer exists and returns how many
/// rows were removed.
///
/// Closing a pane deletes its blocks, but a crash or a killed process can leave rows
/// behind. `blocks.pane_leaf_uuid` deliberately has no foreign key, so nothing else
/// cleans them up; they waste space and every block write walks the table.
pub(super) fn delete_orphaned_blocks(
    conn: &mut SqliteConnection,
) -> Result<usize, diesel::result::Error> {
    diesel::sql_query(
        "DELETE FROM blocks WHERE pane_leaf_uuid NOT IN (SELECT uuid FROM terminal_panes)",
    )
    .execute(conn)
}

/// Returns the most recent [`MAX_TERMINAL_BLOCKS_TO_PERSIST_PER_SESSION`] block list items for each
/// session. The items are in chronological order.
pub(super) fn get_all_restored_blocks(
    conn: &mut SqliteConnection,
) -> Result<PersistedBlocks, diesel::result::Error> {
    let terminal_sessions = schema::terminal_panes::table
        .select(model::TerminalSession::as_select())
        .load::<model::TerminalSession>(conn)?;

    let block_lists = Block::belonging_to(&terminal_sessions)
        .select(Block::as_select())
        .order_by(schema::blocks::columns::id.asc())
        .load::<Block>(conn)?
        .grouped_by(&terminal_sessions);

    let mut all_block_items_by_pane = block_lists
        .into_iter()
        .zip(terminal_sessions)
        .map(|(blocks, terminal_pane)| {
            (
                PaneUuid(terminal_pane.uuid),
                blocks.into_iter().map(Into::into).collect(),
            )
        })
        .collect::<HashMap<_, Vec<SerializedBlockListItem>>>();

    for blocks in all_block_items_by_pane.values_mut() {
        blocks.sort_by_key(|item| item.start_ts());
        // Only keep most recent command blocks
        blocks.drain(
            0..blocks
                .len()
                .saturating_sub(MAX_TERMINAL_BLOCKS_TO_PERSIST_PER_SESSION as usize),
        );
    }

    Ok(all_block_items_by_pane)
}

pub(super) fn save_block(
    conn: &mut SqliteConnection,
    pane_id: Vec<u8>,
    block: &SerializedBlock,
    is_local_block: bool,
) -> Result<(), Error> {
    save_block_with_limits(
        conn,
        pane_id,
        block,
        is_local_block,
        MAX_TERMINAL_BLOCKS_TO_PERSIST_PER_SESSION,
        MAX_PERSISTED_STYLIZED_OUTPUT_BYTES_PER_SESSION,
    )
}

fn save_block_with_limits(
    conn: &mut SqliteConnection,
    pane_id: Vec<u8>,
    block: &SerializedBlock,
    is_local_block: bool,
    max_blocks: i64,
    max_output_bytes: i64,
) -> Result<(), Error> {
    use schema::blocks::dsl::*;
    conn.transaction::<_, Error, _>(|conn| {
        let new_block = create_block(pane_id.clone(), block, is_local_block);
        diesel::insert_into(schema::blocks::dsl::blocks)
            .values(&new_block)
            .on_conflict((pane_leaf_uuid, block_id))
            .do_update()
            .set(&new_block)
            .execute(conn)?;

        let saved_block_sizes = schema::blocks::dsl::blocks
            .filter(pane_leaf_uuid.eq(&pane_id))
            .filter(id.is_not_null())
            .select((id, stylized_output_bytes))
            .order(id.desc())
            .limit(max_blocks.saturating_add(1).max(1))
            .load::<(Option<i32>, i64)>(conn)?;

        let per_block_limit = MAX_PERSISTED_STYLIZED_OUTPUT_BYTES as i64;
        let mut retained_output_bytes = 0_i64;
        let mut retained_blocks = 0_i64;
        let mut first_id_to_delete = None;
        for (saved_id, output_bytes) in saved_block_sizes {
            let Some(saved_id) = saved_id else {
                continue;
            };
            let output_bytes = output_bytes.clamp(0, per_block_limit);
            if retained_blocks >= max_blocks
                || retained_output_bytes.saturating_add(output_bytes) > max_output_bytes
            {
                first_id_to_delete = Some(saved_id);
                break;
            }
            retained_blocks += 1;
            retained_output_bytes = retained_output_bytes.saturating_add(output_bytes);
        }

        if let Some(first_id_to_delete) = first_id_to_delete {
            diesel::delete(
                schema::blocks::dsl::blocks
                    .filter(pane_leaf_uuid.eq(&pane_id))
                    .filter(id.le(first_id_to_delete)),
            )
            .execute(conn)?;
        }

        Ok(())
    })
}

// TODO(vorporeal): can move this to a `to_persisted_block()` function on `SerializedBlock`
// to get it out of the persistence layer.
fn create_block<'a>(
    pane_leaf_uuid: Vec<u8>,
    block: &'a SerializedBlock,
    is_local: bool,
) -> model::NewBlock<'a> {
    model::NewBlock {
        block_id: block.id.as_str(),
        pane_leaf_uuid,
        stylized_command: &block.stylized_command,
        stylized_output: &block.stylized_output,
        pwd: block.pwd.as_ref(),
        // This sqlite column still uses the legacy `git_branch` name, but it now stores the
        // block's git head for backwards compatibility with existing persisted data.
        git_branch: block.git_head.as_ref(),
        git_branch_name: block.git_branch_name.as_ref(),
        virtual_env: block.virtual_env.as_ref(),
        conda_env: block.conda_env.as_ref(),
        exit_code: block.exit_code.value(),
        did_execute: block.did_execute,
        completed_ts: block.completed_ts.map(|ts| ts.naive_utc()),
        start_ts: block.start_ts.map(|ts| ts.naive_utc()),
        ps1: block.ps1.as_ref(),
        rprompt: block.rprompt.as_ref(),
        honor_ps1: block.honor_ps1,
        is_background: block.is_background,
        shell: block.shell_host.as_ref().map(|host| host.shell_type.name()),
        user: block.shell_host.as_ref().map(|host| host.user.as_str()),
        host: block.shell_host.as_ref().map(|host| host.hostname.as_str()),
        prompt_snapshot: block.prompt_snapshot.as_ref(),
        ai_metadata: block.ai_metadata.as_ref(),
        is_local: Some(is_local),
        agent_view_visibility: block
            .agent_view_visibility
            .as_ref()
            .and_then(|v| serde_json::to_string(v).ok()),
        stylized_output_bytes: i64::try_from(block.stylized_output.len()).unwrap_or(i64::MAX),
    }
}

pub(super) fn delete_blocks(conn: &mut SqliteConnection, pane_id: Vec<u8>) -> Result<(), Error> {
    use schema::blocks::dsl::*;
    conn.transaction::<_, Error, _>(|conn| {
        diesel::delete(schema::blocks::dsl::blocks.filter(pane_leaf_uuid.eq(pane_id.clone())))
            .execute(conn)?;
        Ok(())
    })
}

pub(super) fn delete_block(
    conn: &mut SqliteConnection,
    pane_id: Vec<u8>,
    target_block_id: String,
) -> Result<(), Error> {
    use schema::blocks::dsl::*;
    diesel::delete(
        blocks
            .filter(pane_leaf_uuid.eq(pane_id))
            .filter(block_id.eq(target_block_id)),
    )
    .execute(conn)?;
    Ok(())
}

pub(super) fn update_block_agent_view_visibility(
    conn: &mut SqliteConnection,
    target_block_id: &str,
    visibility: &SerializedAgentViewVisibility,
) -> anyhow::Result<()> {
    use schema::blocks::dsl::*;
    let visibility_json = serde_json::to_string(visibility)?;
    diesel::update(blocks.filter(block_id.eq(target_block_id)))
        .set(agent_view_visibility.eq(visibility_json))
        .execute(conn)?;
    Ok(())
}

pub(super) fn delete_ai_conversation(
    conn: &mut SqliteConnection,
    conversation_id_str: &str,
) -> anyhow::Result<()> {
    use schema::ai_queries::dsl as queries_dsl;

    conn.transaction::<_, Error, _>(|conn| {
        // Delete the AI query
        diesel::delete(
            queries_dsl::ai_queries.filter(queries_dsl::conversation_id.eq(conversation_id_str)),
        )
        .execute(conn)?;

        Ok(())
    })?;

    Ok(())
}

#[cfg(test)]
#[path = "block_list_tests.rs"]
mod tests;
