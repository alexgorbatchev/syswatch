// The desktop app runs this companion on demand for a local agent process.
package main

import (
	"context"
	"encoding/json"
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
}

func started(ctx context.Context, pid int32) (int64, error) {
	p, err := process.NewProcessWithContext(ctx, pid)
	if err != nil {
		return 0, err
	}
	return p.CreateTimeWithContext(ctx)
}

func sessions(ctx context.Context, harness watcher.Harness, pid int32, start int64) ([]session, error) {
	matches := make([]session, 0)
	actual, err := started(ctx, pid)
	// SysWatch samples the start time at second resolution.
	if err != nil || actual/1000 != start {
		return matches, nil
	}
	list, err := watcher.Snapshot(ctx, watcher.Config{Harnesses: []watcher.Harness{harness}})
	if err != nil {
		return nil, err
	}
	if current, err := started(ctx, pid); err != nil || current != actual {
		return matches, nil
	}
	for _, found := range list {
		if found.PID == int(pid) && found.SessionID != "" {
			matches = append(matches, session{ID: found.SessionID, Name: found.Name, State: string(found.State)})
		}
	}
	return matches, nil
}

func run(args []string, output io.Writer) error {
	if len(args) != 3 {
		return fmt.Errorf("expected harness, PID, and process start time")
	}
	pid, err := strconv.ParseInt(args[1], 10, 32)
	if err != nil || pid <= 0 {
		return fmt.Errorf("invalid PID")
	}
	start, err := strconv.ParseInt(args[2], 10, 64)
	if err != nil || start <= 0 {
		return fmt.Errorf("invalid process start time")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	found, err := sessions(ctx, watcher.Harness(args[0]), int32(pid), start)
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
