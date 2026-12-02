// The desktop app runs this companion on demand for a local agent process.
package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"strconv"
	"time"

	watcher "github.com/alexgorbatchev/agent-watcher"
	"github.com/shirou/gopsutil/v4/process"
)

type session struct {
	ID    string `json:"id"`
	Name  string `json:"name"`
	State string `json:"state"`
	// Guess tells why a session is listed that cannot be matched to the process;
	// empty for a session that is.
	Guess string `json:"guess,omitempty"`
	// LastActivity is when a guessed session was last seen at work, in Unix
	// milliseconds.
	LastActivity int64 `json:"lastActivity,omitempty"`
}

func started(ctx context.Context, pid int32) (int64, error) {
	p, err := process.NewProcessWithContext(ctx, pid)
	if err != nil {
		return 0, err
	}
	return p.CreateTimeWithContext(ctx)
}

type target struct {
	harness watcher.Harness
	pid     int32
	start   int64
}

func sessions(ctx context.Context, targets []target) ([]session, error) {
	matches := make([]session, 0)
	verified := make(map[target]int64)
	var harnesses []watcher.Harness
	seen := make(map[watcher.Harness]bool)
	for _, target := range targets {
		actual, err := started(ctx, target.pid)
		// SysWatch samples the start time at second resolution.
		if err != nil || actual/1000 != target.start {
			continue
		}
		verified[target] = actual
		if !seen[target.harness] {
			harnesses = append(harnesses, target.harness)
			seen[target.harness] = true
		}
	}
	if len(verified) == 0 {
		return matches, nil
	}
	list, err := watcher.Snapshot(ctx, watcher.Config{Harnesses: harnesses})
	for target, actual := range verified {
		if current, err := started(ctx, target.pid); err != nil || current != actual {
			delete(verified, target)
		}
	}
	// Matched sessions come first, then what is only guessed of the same processes.
	var guesses []session
	var errs []error
	for _, target := range targets {
		actual, ok := verified[target]
		if !ok {
			continue
		}
		delete(verified, target)
		matched := false
		for _, found := range list {
			if found.Harness != target.harness || found.PID != int(target.pid) || found.SessionID == "" {
				continue
			}
			matched = true
			matches = append(matches, session{ID: found.SessionID, Name: found.Name, State: string(found.State)})
			if target.harness == watcher.HarnessClaudeCode && !found.Subagent {
				guesses = append(guesses, unfinishedSubagents(ctx, found, time.UnixMilli(actual), time.Now())...)
			}
		}
		// A Codex app server serves threads without a working directory to match.
		if target.harness == watcher.HarnessCodex && !matched {
			logged, err := loggedThreads(ctx, codexHome(), target.pid, actual)
			if err != nil {
				errs = append(errs, err)
			}
			guesses = append(guesses, logged...)
		}
	}
	listed := make(map[string]bool)
	for _, found := range matches {
		listed[found.ID] = true
	}
	for _, guess := range guesses {
		if !listed[guess.ID] {
			listed[guess.ID] = true
			matches = append(matches, guess)
		}
	}
	if len(matches) == 0 {
		if err := errors.Join(append(errs, err)...); err != nil {
			return nil, err
		}
	}
	return matches, nil
}

func run(args []string, output io.Writer) error {
	if len(args) == 0 || len(args)%3 != 0 {
		return fmt.Errorf("expected harness, PID, and process start time")
	}
	targets := make([]target, 0, len(args)/3)
	for i := 0; i < len(args); i += 3 {
		pid, err := strconv.ParseInt(args[i+1], 10, 32)
		if err != nil || pid <= 0 {
			return fmt.Errorf("invalid PID")
		}
		start, err := strconv.ParseInt(args[i+2], 10, 64)
		if err != nil || start <= 0 {
			return fmt.Errorf("invalid process start time")
		}
		targets = append(targets, target{watcher.Harness(args[i]), int32(pid), start})
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	found, err := sessions(ctx, targets)
	if err != nil {
		return err
	}
	return json.NewEncoder(output).Encode(found)
}

func main() {
	if err := run(os.Args[1:], os.Stdout); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
