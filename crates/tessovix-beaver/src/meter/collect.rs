//! Lines to records: filters, deduplication and failure loops.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, Read};

use super::format::{FileParser, LogFormat};
use super::parse::{Body, Entry, Prompt, Request, ToolResult};
use super::quota::Quotas;
use super::startup::listings::Collected;
use super::trace::Trace;

/// The meter skips a line that is longer than this.
pub(super) const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
/// Most entries in each map of the records.
pub(super) const ENTRY_CAP: usize = 2_000_000;
/// This number of failed tool results in a row is a failure loop.
pub(super) const LOOP_FAILURES: u32 = 3;

/// The lines that the meter counts.
#[derive(Debug, Default)]
pub struct Filter {
    /// Oldest time that counts, in Unix milliseconds.
    pub since_ms: u64,
    /// Text that the working directory of a line must contain.
    pub project: Option<String>,
}

impl Filter {
    fn keeps(&self, entry: &Entry) -> bool {
        let in_project = self
            .project
            .as_deref()
            .is_none_or(|text| entry.cwd.as_deref().is_some_and(|cwd| cwd.contains(text)));
        entry.ts_ms >= self.since_ms && in_project
    }
}

/// One tool call.
#[derive(Debug)]
pub(super) struct ToolUse {
    pub(super) name: String,
    /// The program of a `Bash` command, never its arguments.
    pub(super) program: Option<String>,
    /// False if only lines outside the filter hold the call. Its name is still necessary.
    pub(super) counted: bool,
}

/// All that the meter keeps from the logs.
#[derive(Debug, Default)]
pub struct Records {
    requests: HashMap<(String, String), Request>,
    /// User prompts of each session.
    pub(super) prompts: HashMap<String, u64>,
    /// Ids of the counted prompts, for the formats that give them.
    prompt_ids: HashSet<String>,
    /// Tool calls by id.
    pub(super) tool_uses: HashMap<String, ToolUse>,
    /// Tool results by the id of the call.
    pub(super) tool_results: HashMap<String, ToolResult>,
    pub(super) failure_loops: u64,
    pub(super) skipped_lines: u64,
    pub(super) files_read: u64,
    pub(super) unreadable_files: u64,
    /// Compressed log files that the meter did not read.
    pub(super) compressed_files: u64,
    /// The newest quota snapshot of each limit. The filter does not apply.
    pub(super) quotas: Quotas,
    /// The format of the logs.
    pub(super) format: LogFormat,
    /// The events of the cost breakdown. Empty if the run is no trace run.
    pub(super) trace: Trace,
    /// True if a map was full and the meter dropped an entry.
    pub(super) cap_reached: bool,
    /// The skill and agent lists and their uses. Claude Code only.
    pub(super) listings: Collected,
}

impl Records {
    /// The request with this key, if it is in the records.
    pub(super) fn request(&self, key: &(String, String)) -> Option<&Request> {
        self.requests.get(key)
    }

    /// The requests, each one time.
    pub(super) fn requests(&self) -> impl Iterator<Item = &Request> {
        self.requests.values()
    }
}

/// The rank of one line of a request: the line with the lowest rank is the one that the meter
/// keeps. One request can occur on many lines, and in many files: a streamed message has a line
/// for each block, and a forked subagent or a resumed session copies the lines of the first
/// session. The key is a total order, so the order of the files cannot change the result:
/// 1. the most output tokens (a streamed line grows),
/// 2. a main line before a copy in a subagent file (the main line is the original),
/// 3. the earliest time (the request started then),
/// 4. the lower session id,
/// 5. the model and the token counts, larger counts first.
fn copy_rank(request: &Request) -> impl Ord + '_ {
    (
        Reverse(request.tokens.output()),
        request.subagent,
        request.ts_ms,
        &request.session,
        &request.model,
        Reverse(request.tokens.0),
    )
}

/// True if `map` can take `key`: the key is in it, or it is not full.
fn has_room<K, V>(map: &HashMap<K, V>, key: &K, cap: usize, cap_reached: &mut bool) -> bool
where
    K: std::hash::Hash + Eq,
{
    let room = map.len() < cap || map.contains_key(key);
    *cap_reached |= !room;
    room
}

/// Builds [`Records`] from the files, one line at a time.
pub(super) struct Collector {
    filter: Filter,
    cap: usize,
    records: Records,
    /// The parser of the current file.
    parser: FileParser,
    /// Failed tool results in a row in the current file.
    failures: u32,
}

impl Collector {
    pub(super) fn new(filter: Filter, cap: usize) -> Self {
        Self {
            filter,
            cap,
            records: Records::default(),
            parser: LogFormat::default().parser(false),
            failures: 0,
        }
    }

    /// Reads logs of this format. The default is Claude Code.
    pub(super) fn format(mut self, format: LogFormat) -> Self {
        self.records.format = format;
        self
    }

    /// Keeps the events of each transcript for the cost breakdown.
    pub(super) fn traced(mut self) -> Self {
        self.records.trace.enabled = true;
        self
    }

    /// Starts the next session of a database: a failure loop does not cross sessions.
    pub(super) fn new_session(&mut self) {
        self.failures = 0;
    }

    /// Counts a database that the meter read, or could not read.
    pub(super) fn add_database(&mut self, read: bool) {
        match read {
            true => self.records.files_read += 1,
            false => self.unreadable_file(),
        }
    }

    /// Counts a line or a database row that the meter cannot use.
    pub(super) fn skipped_line(&mut self) {
        self.records.skipped_lines += 1;
    }

    /// Reads one session file. A read error ends the file and counts it as unreadable.
    pub(super) fn add_file(&mut self, reader: impl BufRead) {
        self.failures = 0;
        self.parser = self.records.format.parser(self.records.trace.enabled);
        self.records.trace.start_context();
        let read = self.read_lines(reader);
        self.parser.end_file();
        self.add_queued();
        match read {
            Ok(()) => self.records.files_read += 1,
            Err(_) => self.unreadable_file(),
        }
    }

    pub(super) fn unreadable_file(&mut self) {
        self.records.unreadable_files += 1;
    }

    pub(super) fn compressed_files(&mut self, count: usize) {
        self.records.compressed_files = count as u64;
    }

    pub(super) fn finish(self) -> Records {
        self.records
    }

    fn read_lines(&mut self, mut reader: impl BufRead) -> io::Result<()> {
        let mut line = Vec::new();
        // One byte more than the limit shows that a line is too long.
        let limit = MAX_LINE_BYTES as u64 + 1;
        loop {
            line.clear();
            if Read::take(&mut reader, limit).read_until(b'\n', &mut line)? == 0 {
                return Ok(());
            }
            if line.last() == Some(&b'\n') {
                line.pop();
            } else if line.len() > MAX_LINE_BYTES {
                reader.skip_until(b'\n')?;
                self.records.skipped_lines += 1;
                continue;
            }
            self.add_line(&line);
        }
    }

    fn add_line(&mut self, line: &[u8]) {
        if line.trim_ascii().is_empty() {
            return;
        }
        match self.parser.parse_line(line) {
            Ok(None) => {}
            Ok(Some(entry)) => self.add_entry(entry),
            Err(_) => self.records.skipped_lines += 1,
        }
        self.add_queued();
    }

    /// Counts the entries that the parser kept back.
    fn add_queued(&mut self) {
        while let Some(entry) = self.parser.take_queued() {
            self.add_entry(entry);
        }
    }

    /// Counts one entry, if the filter keeps it.
    pub(super) fn add_entry(&mut self, mut entry: Entry) {
        let counted = self.filter.keeps(&entry);
        if counted && !self.records.trace.add(&mut entry, self.cap) {
            self.records.cap_reached = true;
        }
        for event in entry.listing.into_iter().filter(|_| counted) {
            let listings = &mut self.records.listings;
            listings.add(event, entry.ts_ms, &entry.session);
        }
        match entry.body {
            Body::Assistant { request, tool_uses } => {
                for (id, name, program) in tool_uses {
                    self.add_tool_use(id, name, program, counted);
                }
                if let Some((key, mut data)) = request.filter(|_| counted) {
                    data.ts_ms = entry.ts_ms;
                    if self.records.format.first_copy_wins() {
                        self.add_first_request(key, data);
                    } else {
                        self.add_request(key, data);
                    }
                }
            }
            Body::User { prompt, results } if counted => {
                for (id, mut result) in results {
                    result.ts_ms = entry.ts_ms;
                    result.session.clone_from(&entry.session);
                    self.add_tool_result(id, result);
                }
                if let Some(prompt) = prompt {
                    self.add_prompt(entry.session, prompt);
                }
            }
            Body::User { .. } => {}
            Body::TraceOnly | Body::ListingOnly => {}
            Body::Usage { request, quota } => {
                if let Some(quota) = quota {
                    self.records.quotas.add(entry.ts_ms, quota);
                }
                if let Some((key, mut data)) = request.filter(|_| counted) {
                    data.ts_ms = entry.ts_ms;
                    self.add_first_request(key, data);
                }
            }
        }
    }

    /// Keeps one line of a request. The order of the files and lines does not change the result:
    /// see [`copy_rank`].
    fn add_request(&mut self, key: (String, String), data: Request) {
        let records = &mut self.records;
        if !has_room(&records.requests, &key, self.cap, &mut records.cap_reached) {
            return;
        }
        let replaces = records
            .requests
            .get(&key)
            .is_none_or(|old| copy_rank(&data) < copy_rank(old));
        if replaces {
            records.requests.insert(key, data);
        }
    }

    /// Keeps the first line of a request. The later lines are copies.
    fn add_first_request(&mut self, key: (String, String), data: Request) {
        let records = &mut self.records;
        if has_room(&records.requests, &key, self.cap, &mut records.cap_reached) {
            records.requests.entry(key).or_insert(data);
        }
    }

    fn add_prompt(&mut self, session: String, prompt: Prompt) {
        if prompt.0.is_some_and(|id| !self.first_prompt(id)) {
            return;
        }
        let records = &mut self.records;
        if has_room(
            &records.prompts,
            &session,
            self.cap,
            &mut records.cap_reached,
        ) {
            *records.prompts.entry(session).or_default() += 1;
        }
    }

    /// True if no counted prompt has the id. A full set takes no new id.
    fn first_prompt(&mut self, id: String) -> bool {
        let records = &mut self.records;
        if records.prompt_ids.contains(&id) {
            return false;
        }
        let room = records.prompt_ids.len() < self.cap;
        records.cap_reached |= !room;
        room && records.prompt_ids.insert(id)
    }

    fn add_tool_use(&mut self, id: String, name: String, program: Option<String>, counted: bool) {
        let records = &mut self.records;
        if has_room(&records.tool_uses, &id, self.cap, &mut records.cap_reached) {
            let call = records.tool_uses.entry(id).or_insert(ToolUse {
                name,
                program,
                counted,
            });
            call.counted |= counted;
        }
    }

    /// Counts a new result and the failure loop that it can complete.
    fn add_tool_result(&mut self, id: String, result: ToolResult) {
        let records = &mut self.records;
        if records.tool_results.contains_key(&id)
            || !has_room(
                &records.tool_results,
                &id,
                self.cap,
                &mut records.cap_reached,
            )
        {
            return;
        }
        self.failures = if result.is_error {
            self.failures.saturating_add(1)
        } else {
            0
        };
        if self.failures == LOOP_FAILURES {
            records.failure_loops += 1;
        }
        records.tool_results.insert(id, result);
    }
}
