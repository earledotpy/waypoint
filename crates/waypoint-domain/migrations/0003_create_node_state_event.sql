-- A node's history: one row per recorded state change, creation included.
-- The table is append-only: rows are added, never edited or deleted. The
-- Rust domain layer enforces that by never writing an UPDATE or DELETE for
-- this table.
-- The conventions behind every line are in docs/adr/0002-table-conventions.md.
CREATE TABLE node_state_event (
    -- UUIDv7 text (ADR 0002 rule 1). Because UUIDv7 starts with the time it
    -- was made, sorting by id orders events made in the same millisecond.
    id         TEXT PRIMARY KEY NOT NULL,

    -- The node whose state changed. Nodes are never deleted (Retired is a
    -- mark on skill_node), so no ON DELETE clause is needed.
    node_id    TEXT NOT NULL REFERENCES skill_node (id),

    -- The state before this change. NULL for a creation event (the node had
    -- no state before it existed); a SQL CHECK constraint lets NULL through.
    from_state TEXT CHECK (from_state IN ('locked', 'available', 'in_progress', 'evidenced')),

    -- The state after this change.
    to_state   TEXT NOT NULL CHECK (to_state IN ('locked', 'available', 'in_progress', 'evidenced')),

    -- Who caused the change. Exactly two values, which is P2 written as a
    -- rule: nothing else can ever change a node's state.
    actor      TEXT NOT NULL CHECK (actor IN ('human', 'prerequisite_math')),

    -- Optional id of the record that triggered the change. There is no
    -- foreign key here because it can point at an edge, a session or an
    -- evidence record, and an edge it points at may also be removed later.
    -- The human-readable explanation lives in `reason` instead.
    cause_ref  TEXT,

    -- Why the change happened, in plain words. A human writes it when they
    -- reopen a node, and the domain writes it for prerequisite arithmetic,
    -- e.g. `prerequisite "Write a for loop" added`. It is a snapshot, so it
    -- stays true even after an edge is removed or a node's title changes
    -- (issue #43, Q2).
    reason     TEXT,

    -- ISO 8601 UTC timestamp with milliseconds (ADR 0002 rule 2).
    at         TEXT NOT NULL
) STRICT;
