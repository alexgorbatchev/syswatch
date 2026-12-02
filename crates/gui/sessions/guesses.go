package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"

	watcher "github.com/alexgorbatchev/agent-watcher"
	"github.com/alexgorbatchev/agent-watcher/scanner"
	// The watcher's parser already links this driver, so reading Codex's
	// databases adds nothing to the helper's size.
	_ "modernc.org/sqlite"
)

// Why a session is listed although nothing records that it belongs to the process.
const (
	// The Codex app server logged work on the thread since it started.
	guessLogged = "logged"
	// A Claude Code subagent's transcript was written recently and has not ended.
	guessUnfinished = "unfinished"
)

// How recently an unfinished subagent transcript must have been written. A running
// subagent writes on every step; an older one was most likely interrupted.
const unfinishedWithin = 30 * time.Minute

// codexHome is where Codex keeps its state.
func codexHome() string {
	if home := os.Getenv("CODEX_HOME"); home != "" {
		return home
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return ""
	}
	return filepath.Join(home, ".codex")
}

// newest returns the database of the highest version Codex keeps as
// <name>_<version>.sqlite in dir, or "" when there is none.
func newest(dir, name string) string {
	matches, _ := filepath.Glob(filepath.Join(dir, name+"_*.sqlite"))
	found, highest := "", -1
	for _, path := range matches {
		version, err := strconv.Atoi(strings.TrimSuffix(strings.TrimPrefix(filepath.Base(path), name+"_"), ".sqlite"))
		if err == nil && version > highest {
			found, highest = path, version
		}
	}
	return found
}

// readOnly opens a database for reading alone. Its write-ahead log is read too. One
// pass over the logs reuses no page, so a small cache keeps the peak memory low.
func readOnly(path string) (*sql.DB, error) {
	escaped := strings.NewReplacer("%", "%25", "?", "%3f", "#", "%23").Replace(filepath.ToSlash(path))
	return sql.Open("sqlite", "file:"+escaped+"?mode=ro&_pragma=busy_timeout(100)&_pragma=cache_size(-256)")
}

// loggedThreads lists the threads a Codex process logged work on since it started
// (Unix milliseconds), most recent first. Codex records no thread a process has
// open, and prunes old rows, so these may be finished or missing.
func loggedThreads(ctx context.Context, dir string, pid int32, started int64) ([]session, error) {
	path := newest(dir, "logs")
	if path == "" {
		return nil, nil
	}
	db, err := readOnly(path)
	if err != nil {
		return nil, err
	}
	defer func() { _ = db.Close() }() // Opened read-only; nothing to flush.
	rows, err := db.QueryContext(ctx, `select thread_id, max(ts) from logs
		where process_uuid like ? and thread_id is not null and ts >= ?
		group by thread_id order by max(ts) desc, thread_id`,
		fmt.Sprintf("pid:%d:%%", pid), started/1000)
	if err != nil {
		return nil, fmt.Errorf("reading Codex logs: %w", err)
	}
	defer func() { _ = rows.Close() }()
	var found []session
	for rows.Next() {
		var id string
		var last int64
		if err := rows.Scan(&id, &last); err != nil {
			return nil, fmt.Errorf("reading Codex logs: %w", err)
		}
		found = append(found, session{ID: id, Guess: guessLogged, LastActivity: last * 1000})
	}
	if err := rows.Err(); err != nil {
		return nil, fmt.Errorf("reading Codex logs: %w", err)
	}
	names := threadNames(ctx, dir, found)
	for i := range found {
		found[i].Name = names[found[i].ID]
	}
	return found, nil
}

// threadNames reads the names Codex shows for threads. Threads it keeps no record of
// have none, and a failure leaves all of them unnamed.
func threadNames(ctx context.Context, dir string, threads []session) map[string]string {
	names := make(map[string]string)
	path := newest(dir, "state")
	if path == "" || len(threads) == 0 {
		return names
	}
	ids := make([]string, len(threads))
	for i, thread := range threads {
		ids[i] = thread.ID
	}
	wanted, _ := json.Marshal(ids)
	db, err := readOnly(path)
	if err != nil {
		return names
	}
	defer func() { _ = db.Close() }() // Opened read-only; nothing to flush.
	rows, err := db.QueryContext(ctx, `select id, coalesce(nullif(name, ''), title) from threads
		where id in (select value from json_each(?))`, string(wanted))
	if err != nil {
		return names
	}
	defer func() { _ = rows.Close() }()
	for rows.Next() {
		var id, name string
		if rows.Scan(&id, &name) == nil {
			names[id] = name
		}
	}
	return names
}

// unfinishedSubagents lists a Claude Code session's subagents whose transcripts were
// written since its process started and recently, without a final answer. Claude
// Code records no subagent as running, and an interrupted one looks the same.
func unfinishedSubagents(ctx context.Context, parent watcher.Session, started, now time.Time) []session {
	if parent.TranscriptPath == "" {
		return nil
	}
	found, _ := (&scanner.ClaudeCodeScanner{}).DiscoverSubagents(scanner.SessionDescriptor{
		SessionID:      parent.SessionID,
		TranscriptPath: parent.TranscriptPath,
	})
	var unfinished []session
	for _, subagent := range found {
		info, err := os.Stat(subagent.TranscriptPath)
		if err != nil || info.ModTime().Before(started) || now.Sub(info.ModTime()) > unfinishedWithin {
			continue
		}
		if ended(ctx, subagent.TranscriptPath) {
			continue
		}
		unfinished = append(unfinished, session{
			ID:           subagent.SubagentID,
			Name:         subagentName(subagent.TranscriptPath),
			Guess:        guessUnfinished,
			LastActivity: info.ModTime().UnixMilli(),
		})
	}
	return unfinished
}

// ended tells whether a transcript's last message is a final answer. A transcript
// that cannot be read counts as ended, so that nothing is guessed from it.
func ended(ctx context.Context, path string) bool {
	final := true
	_, err := scanner.ExtractLastActiveTimestamp(ctx, path, func(line []byte) (int64, bool, error) {
		var record struct {
			Type    string `json:"type"`
			Message struct {
				StopReason string `json:"stop_reason"`
			} `json:"message"`
		}
		if err := json.Unmarshal(line, &record); err != nil {
			return 0, false, err
		}
		if record.Type != "user" && record.Type != "assistant" {
			return 0, false, nil
		}
		final = record.Type == "assistant" && record.Message.StopReason == "end_turn"
		return 1, true, nil
	})
	return err != nil || final
}

// subagentName is what the subagent was asked to do, as Claude Code keeps it beside
// the transcript, or its kind of agent.
func subagentName(transcript string) string {
	data, err := os.ReadFile(strings.TrimSuffix(transcript, ".jsonl") + ".meta.json")
	if err != nil {
		return ""
	}
	var meta struct {
		Description string `json:"description"`
		AgentType   string `json:"agentType"`
	}
	if json.Unmarshal(data, &meta) != nil {
		return ""
	}
	if meta.Description != "" {
		return meta.Description
	}
	return meta.AgentType
}
