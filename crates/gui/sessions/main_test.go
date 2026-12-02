package main

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"math"
	"os"
	"path/filepath"
	"testing"

	watcher "github.com/alexgorbatchev/agent-watcher"
)

func TestLinksLivePIDAndRejectsStaleStart(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("HOME", dir)
	t.Setenv("XDG_DATA_HOME", dir)
	t.Setenv("CLAUDE_CONFIG_DIR", dir)
	t.Setenv("CLAUDE_SESSIONS_DIR", dir)
	pid := int32(os.Getpid())
	record := fmt.Sprintf(`{"pid":%d,"sessionId":"test-session","cwd":%q,"name":"Review the build","nameSource":"derived","status":"working"}`, pid, dir)
	if err := os.WriteFile(filepath.Join(dir, "live.json"), []byte(record), 0600); err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()
	start, err := started(ctx, pid)
	if err != nil {
		t.Fatal(err)
	}
	var output bytes.Buffer
	args := []string{string(watcher.HarnessClaudeCode), fmt.Sprint(pid), fmt.Sprint(start / 1000)}
	batch := append(append([]string{}, args...), string(watcher.HarnessCodex), fmt.Sprint(math.MaxInt32), "1")
	if err := run(batch, &output); err != nil {
		t.Fatal(err)
	}
	var linked []session
	if err := json.Unmarshal(output.Bytes(), &linked); err != nil {
		t.Fatal(err)
	}
	if len(linked) != 1 || linked[0].ID != "test-session" || linked[0].Name != "Review the build" {
		t.Fatalf("expected the session for PID %d, got %v", pid, linked)
	}
	found, err := sessions(ctx, []target{{watcher.HarnessClaudeCode, pid, start/1000 - 1}})
	if err != nil || len(found) != 0 {
		t.Fatalf("stale process start matched %v, %v", found, err)
	}
	if err := run([]string{"unknown", fmt.Sprint(pid), args[2]}, io.Discard); err == nil {
		t.Fatal("accepted an unknown harness")
	}
}

func TestRejectsBadLookupRequests(t *testing.T) {
	for _, args := range [][]string{
		{},
		{"codex", "0", "1"},
		{"agy", "1", "bad"},
	} {
		if err := run(args, io.Discard); err == nil {
			t.Fatalf("accepted %q", args)
		}
	}
}

func TestCommandPrintsEmptyListForAnExitedProcess(t *testing.T) {
	outputPath := filepath.Join(t.TempDir(), "output")
	output, err := os.Create(outputPath)
	if err != nil {
		t.Fatal(err)
	}
	defer output.Close()
	args, stdout := os.Args, os.Stdout
	defer func() { os.Args, os.Stdout = args, stdout }()
	os.Args = []string{"syswatch-agent-sessions", "codex", fmt.Sprint(math.MaxInt32), "1"}
	os.Stdout = output
	main()
	bytes, err := os.ReadFile(outputPath)
	if err != nil || string(bytes) != "[]\n" {
		t.Fatalf("expected an empty JSON list, got %q, %v", bytes, err)
	}
}
