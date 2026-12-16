# Closures

## In plain words

Sometimes you want to hand a tiny one-off instruction to another piece of code — like saying "for every row you read, grab the first column" — without writing a whole named function somewhere else. A closure is that tiny, nameless function written right where it's needed.

## In one line

A closure (`|param| body`) is an unnamed [function](../glossary.md#function) written in place, usually handed straight to a [method](../glossary.md#method) like `query_map` or `map_err`, that can also [borrow](borrowing.md) [variables](../glossary.md#variable) from the code around it.

## Where it appears here

- `crates/waypoint-domain/src/db.rs` — `backfill_creation_events`: `query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))` reads each existing node's `id`, `state` and `created_at` and collects them into a `Vec`.
- `crates/waypoint-domain/src/db.rs` — tests (`user_version`, `table_exists`, `open_turns_on_foreign_keys_and_wal`, `backfill_writes_one_creation_event_per_existing_node`, `backfill_on_an_empty_database_writes_nothing`): `|row| row.get(0)` pulls a column out of a SQLite [row](../glossary.md#table-row-and-column).
- `src-tauri/src/commands.rs` — `create_node` and `list_nodes`: `.map_err(|e| e.to_string())` turns a domain or database [error](../glossary.md#error-and-exception) into plain text for the screen.

## What it does

A closure puts its [parameters](../glossary.md#argument-and-parameter) between vertical bars `|…|`, followed by the body whose result is handed back:

```rust
|e| e.to_string()
|row| row.get(0)
```

Read `|e| e.to_string()` as "given `e`, return `e.to_string()`". You rarely write [types](../glossary.md#type) on a closure's parameters: Rust works them out from the function you hand the closure to. If the body needs more than one line, wrap it in `{ … }`, just like a regular function body.

### Reading rows with `query_map` and `collect`

The main example is in `backfill_creation_events` in `crates/waypoint-domain/src/db.rs`:

```rust
let existing_nodes: Vec<(String, String, String)> = select
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
    .collect::<rusqlite::Result<Vec<_>>>()?;
```

Reading it one step at a time:

1. `select.query_map([], |row| …)` runs the SQL [query](../glossary.md#query) (the `[]` means no query parameters) and hands back an [iterator](../glossary.md#iterator) — a lazy sequence that produces one row at a time as you ask for it, running the closure on each row.
2. Inside the closure, `row.get(0)?`, `row.get(1)?` and `row.get(2)?` read columns 0, 1 and 2 (`id`, `state`, `created_at`) and pack them into a [tuple](../glossary.md#tuple). The closure wraps that tuple in `Ok(…)` because `query_map` expects a [`Result`](result-and-question-mark.md), in case reading a column fails.
3. `.collect::<rusqlite::Result<Vec<_>>>()?` walks through every item the iterator produces and gathers them into a `Vec` (Rust's growable list, like Python's `list`). The `::<…>` syntax is Rust's way of telling a method which [type](../glossary.md#type) to build. Writing `rusqlite::Result<Vec<_>>` tells `collect` to put every `Ok` row into a `Vec` — and if any row is an `Err`, stop right there and hand back that error. The `_` lets Rust fill in the item type from `existing_nodes`, and the final `?` unwraps the `Vec` or returns the error from the function.

When the row-to-value conversion is larger or reused in several places, you can pass a named function by name instead of writing a closure — `list_nodes` in `crates/waypoint-read/src/node.rs` does that with `statement.query_map([], SkillNode::from_row)?`.

## Python comparison

A short Rust closure looks and behaves a lot like a Python `lambda`:

```python
# Rust:   |row| row.get(0)
# Python: lambda row: row[0]

# Rust:   |e| e.to_string()
# Python: lambda e: str(e)
```

And `query_map(…).collect(…)` does the same job as a list comprehension over a `sqlite3` cursor:

```python
existing_nodes = [(row[0], row[1], row[2]) for row in cursor.execute(sql)]
```

Where the comparison breaks:

- **More than one line.** A Python `lambda` can only be a single calculation or value — no assignments, no `if` blocks, no loops. A Rust closure can have `{ … }` with as many lines as you need, and is just as fast as a named function.
- **Borrowing from outside.** A Python `lambda` can freely read variables from the function around it because Python manages memory for you. A Rust closure *borrows* (or takes ownership of) any outer variable it uses, following Rust's [ownership and borrowing](borrowing.md) rules: the compiler checks that those variables live long enough and aren't changed while the closure is using them.

## Why this code uses it

`rusqlite`'s `query_map` and `query_row` don't know what Rust type you want each SQL row turned into, so they ask you to supply the "turn one row into a value" step. Writing a short closure keeps that mapping right beside the `SELECT` columns it reads, instead of scattering tiny single-use helper functions across the file. In `src-tauri/src/commands.rs`, `.map_err(|e| e.to_string())` does the same thing for error conversion: one readable line right where the error crosses to the screen.

## See also

- [SQLite migrations](sqlite-migrations.md): `backfill_creation_events` and passing a named function to `M::up_with_hook`.
- [`Result` and `?`](result-and-question-mark.md): why the closure returns `Ok(…)` and how `?` works inside it.
- [Ownership and borrowing](borrowing.md): the rules a closure follows when it uses variables from outside.
- The Rust Programming Language, [Closures: Anonymous Functions that Capture Their Environment](https://doc.rust-lang.org/book/ch13-01-closures.html)
