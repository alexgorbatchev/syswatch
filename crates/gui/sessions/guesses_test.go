package main

import (
	"context"
	"database/sql"
	"fmt"
	"os"
	"path/filepath"
	"reflect"
	"testing"
	"time"

	watcher "github.com/alexgorbatchev/agent-watcher"
)

// codexDatabases writes Codex's logs and thread state into dir the way Codex keeps
// them: in write-ahead-log mode, with rows that have not reached the database file.
// The returned connections stay open until the test ends, so the rows stay there.
func codexDatabases(t *testing.T, dir string, pid int32, started int64) {
	t.Helper()
	open := func(name string, statements ...string) {
		db, err := sql.Open("sqlite", filepath.Join(dir, name)+"?_pragma=journal_mode(wal)&_pragma=wal_autocheckpoint(0)")
		if err != nil {
			t.Fatal(err)
		}
		db.SetMaxOpenConns(1)
		t.Cleanup(func() { _ = db.Close() })
		for _, statement := range statements {
			if _, err := db.Exec(statement); err != nil {
				t.Fatalf("%s: %v", statement, err)
			}
		}
	}
	since := started / 1000
	open("logs_2.sqlite",
		`create table logs (id integer primary key autoincrement, ts integer not null,
			thread_id text, process_uuid text)`,
		// Before the process started, under a PID now taken by another process.
		fmt.Sprintf(`insert into logs (ts, thread_id, process_uuid) values (%d, 'stale', 'pid:%d:old')`, since-60, pid),
		fmt.Sprintf(`insert into logs (ts, thread_id, process_uuid) values (%d, 'first', 'pid:%d:now')`, since+1, pid),
		fmt.Sprintf(`insert into logs (ts, thread_id, process_uuid) values (%d, 'second', 'pid:%d:now')`, since+5, pid),
		fmt.Sprintf(`insert into logs (ts, thread_id, process_uuid) values (%d, 'first', 'pid:%d:now')`, since+9, pid),
		fmt.Sprintf(`insert into logs (ts, thread_id, process_uuid) values (%d, null, 'pid:%d:now')`, since+10, pid),
		// Another process whose PID starts with the same digits.
		fmt.Sprintf(`insert into logs (ts, thread_id, process_uuid) values (%d, 'other', 'pid:%d0:now')`, since+11, pid),
	)
	// An older version that Codex no longer writes.
	open("logs_1.sqlite", `create table logs (thread_id text)`)
	open("state_5.sqlite",
		`create table threads (id text primary key, title text not null, name text)`,
		`insert into threads values ('first', 'Fix the build', '')`,
		`insert into threads values ('second', 'Untitled', 'Release notes')`,
	)
}

func TestLoggedThreadsAreThoseOfThisProcessSinceItStarted(t *testing.T) {
	dir := t.TempDir()
	pid, started := int32(4242), time.Now().Add(-time.Hour).UnixMilli()
	codexDatabases(t, dir, pid, started)
	found, err := loggedThreads(context.Background(), dir, pid, started)
	if err != nil {
		t.Fatal(err)
	}
	since := started / 1000
	want := []session{
		{ID: "first", Name: "Fix the build", Guess: guessLogged, LastActivity: (since + 9) * 1000},
		{ID: "second", Name: "Release notes", Guess: guessLogged, LastActivity: (since + 5) * 1000},
	}
	if !reflect.DeepEqual(found, want) {
		t.Fatalf("expected %v, got %v", want, found)
	}
}

func TestLoggedThreadsAreOnlyRead(t *testing.T) {
	dir := t.TempDir()
	codexDatabases(t, dir, 1, 1000)
	db, err := readOnly(filepath.Join(dir, "logs_2.sqlite"))
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = db.Close() }()
	if _, err := db.Exec(`insert into logs (ts) values (1)`); err == nil {
		t.Fatal("wrote to Codex's logs")
	}
}

func TestLoggedThreadsWithoutCodexOrItsNames(t *testing.T) {
	ctx := context.Background()
	found, err := loggedThreads(ctx, t.TempDir(), 1, 1000)
	if err != nil || found != nil {
		t.Fatalf("expected nothing without Codex, got %v, %v", found, err)
	}

	// Logs that name no thread record leave the threads unnamed.
	dir := t.TempDir()
	codexDatabases(t, dir, 7, 1000)
	if err := os.WriteFile(filepath.Join(dir, "state_6.sqlite"), []byte("not a database"), 0o600); err != nil {
		t.Fatal(err)
	}
	found, err = loggedThreads(ctx, dir, 7, 1000)
	if err != nil || len(found) != 2 || found[0].Name != "" || found[1].Name != "" {
		t.Fatalf("expected two unnamed threads, got %v, %v", found, err)
	}

	broken := t.TempDir()
	if err := os.WriteFile(filepath.Join(broken, "logs_2.sqlite"), []byte("not a database"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := loggedThreads(ctx, broken, 7, 1000); err == nil {
		t.Fatal("read logs from something that is no database")
	}
}

func TestNewestTakesTheHighestVersion(t *testing.T) {
	dir := t.TempDir()
	for _, name := range []string{"logs_2.sqlite", "logs_10.sqlite", "logs_x.sqlite", "state_3.sqlite"} {
		if err := os.WriteFile(filepath.Join(dir, name), nil, 0o600); err != nil {
			t.Fatal(err)
		}
	}
	if found := newest(dir, "logs"); found != filepath.Join(dir, "logs_10.sqlite") {
		t.Fatalf("expected version 10, got %q", found)
	}
	if found := newest(dir, "goals"); found != "" {
		t.Fatalf("expected none, got %q", found)
	}
}

func TestCodexHomeFollowsItsVariable(t *testing.T) {
	t.Setenv("CODEX_HOME", "/somewhere/codex")
	if home := codexHome(); home != "/somewhere/codex" {
		t.Fatalf("expected CODEX_HOME, got %q", home)
	}
	t.Setenv("CODEX_HOME", "")
	t.Setenv("HOME", "/home/someone")
	if home := codexHome(); home != filepath.Join("/home/someone", ".codex") {
		t.Fatalf("expected the default, got %q", home)
	}
	t.Setenv("HOME", "")
	if home := codexHome(); home != "" {
		t.Fatalf("expected none without a home, got %q", home)
	}
}

// transcript writes lines to path, last written at when.
func transcript(t *testing.T, path string, when time.Time, lines ...string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		t.Fatal(err)
	}
	content := ""
	for _, line := range lines {
		content += line + "\n"
	}
	if err := os.WriteFile(path, []byte(content), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.Chtimes(path, when, when); err != nil {
		t.Fatal(err)
	}
}

const (
	asked    = `{"type":"user","message":{"role":"user","content":"Find it"}}`
	working  = `{"type":"assistant","message":{"role":"assistant","stop_reason":"tool_use"}}`
	answered = `{"type":"assistant","message":{"role":"assistant","stop_reason":"end_turn"}}`
	progress = `{"type":"progress"}`
)

// claudeSession writes a Claude Code session's transcript and its subagents' in dir.
func claudeSession(t *testing.T, dir string, started, now time.Time) watcher.Session {
	t.Helper()
	parent := filepath.Join(dir, "session.jsonl")
	transcript(t, parent, now, asked)
	subagents := filepath.Join(dir, "session", "subagents")
	write := func(id string, when time.Time, meta string, lines ...string) {
		path := filepath.Join(subagents, id+".jsonl")
		transcript(t, path, when, lines...)
		if meta != "" {
			if err := os.WriteFile(filepath.Join(subagents, id+".meta.json"), []byte(meta), 0o600); err != nil {
				t.Fatal(err)
			}
		}
	}
	write("agent-running", now.Add(-time.Minute), `{"description":"Search the code","agentType":"Explore"}`, asked, working, progress, "not json")
	write("agent-waiting", now.Add(-2*time.Minute), `{"agentType":"Explore"}`, asked)
	write("agent-unnamed", now.Add(-3*time.Minute), `not json`, asked, working)
	write("agent-done", now.Add(-time.Minute), "", asked, working, answered)
	write("agent-quiet", now.Add(-unfinishedWithin-time.Minute), "", asked, working)
	write("agent-before", started.Add(-time.Second), "", asked, working)
	write("agent-empty", now.Add(-time.Minute), "", progress)
	if err := os.WriteFile(filepath.Join(subagents, "notes.txt"), nil, 0o600); err != nil {
		t.Fatal(err)
	}
	return watcher.Session{SessionID: "session", TranscriptPath: parent}
}

func TestUnfinishedSubagentsAreRecentAndWithoutAnAnswer(t *testing.T) {
	now := time.Now().Truncate(time.Second)
	started := now.Add(-time.Hour)
	parent := claudeSession(t, t.TempDir(), started, now)
	found := unfinishedSubagents(context.Background(), parent, started, now)
	want := []session{
		{ID: "agent-running", Name: "Search the code", Guess: guessUnfinished, LastActivity: now.Add(-time.Minute).UnixMilli()},
		{ID: "agent-unnamed", Guess: guessUnfinished, LastActivity: now.Add(-3 * time.Minute).UnixMilli()},
		{ID: "agent-waiting", Name: "Explore", Guess: guessUnfinished, LastActivity: now.Add(-2 * time.Minute).UnixMilli()},
	}
	if !reflect.DeepEqual(found, want) {
		t.Fatalf("expected %v, got %v", want, found)
	}
	if found := unfinishedSubagents(context.Background(), watcher.Session{SessionID: "x"}, started, now); found != nil {
		t.Fatalf("a session without a transcript has no subagents, got %v", found)
	}
}

func TestAnUnreadableTranscriptHasEnded(t *testing.T) {
	if !ended(context.Background(), filepath.Join(t.TempDir(), "missing.jsonl")) {
		t.Fatal("guessed from a transcript that is not there")
	}
}

func TestSessionsAddGuessesAfterMatches(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("HOME", dir)
	t.Setenv("XDG_DATA_HOME", dir)
	t.Setenv("CLAUDE_CONFIG_DIR", dir)
	t.Setenv("CLAUDE_SESSIONS_DIR", dir)
	t.Setenv("CODEX_HOME", dir)
	t.Setenv("CODEX_SESSIONS_DIR", filepath.Join(dir, "codex-sessions"))
	ctx := context.Background()
	pid := int32(os.Getpid())
	actual, err := started(ctx, pid)
	if err != nil {
		t.Fatal(err)
	}
	// The test began a moment ago: its subagents were written since, if a few
	// minutes ahead of the clock.
	written := time.Now().Add(5 * time.Minute)
	parent := claudeSession(t, filepath.Join(dir, "projects"), time.UnixMilli(actual), written)
	record := fmt.Sprintf(`{"pid":%d,"sessionId":"session","cwd":%q,"transcriptPath":%q,"status":"working"}`,
		pid, dir, parent.TranscriptPath)
	if err := os.WriteFile(filepath.Join(dir, "live.json"), []byte(record), 0o600); err != nil {
		t.Fatal(err)
	}
	codexDatabases(t, dir, pid, actual)

	found, err := sessions(ctx, []target{
		{watcher.HarnessClaudeCode, pid, actual / 1000},
		{watcher.HarnessCodex, pid, actual / 1000},
	})
	if err != nil {
		t.Fatal(err)
	}
	var ids []string
	for _, found := range found {
		ids = append(ids, found.ID+"/"+found.Guess)
	}
	want := []string{"session/", "agent-running/unfinished", "agent-unnamed/unfinished",
		"agent-waiting/unfinished", "first/logged", "second/logged"}
	if !reflect.DeepEqual(ids, want) {
		t.Fatalf("expected %v, got %v", want, ids)
	}
}

func TestSessionsFailOnlyWhenNothingIsFound(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("HOME", dir)
	t.Setenv("CODEX_HOME", dir)
	t.Setenv("CODEX_SESSIONS_DIR", filepath.Join(dir, "codex-sessions"))
	if err := os.WriteFile(filepath.Join(dir, "logs_2.sqlite"), []byte("not a database"), 0o600); err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()
	pid := int32(os.Getpid())
	actual, err := started(ctx, pid)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := sessions(ctx, []target{{watcher.HarnessCodex, pid, actual / 1000}}); err == nil {
		t.Fatal("hid that Codex's logs could not be read")
	}
}
