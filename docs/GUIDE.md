# FormFrame CLI guide

Use the binary that matches your checkout. For commands below, replace NAME, OP and PATH with real values.

## Find inputs
- `formframe tool index --json` lists operations and workflows. Licensed add-ins may be unavailable.
- Start from one example if needed: `formframe tool template NAME --minimal --json`. Replace sample paths and values.
- Find a name: `formframe tool search motion blur --limit 3 --json`.
- List keys: `formframe tool index --op OP --fields PATH --json`. Use `--with-result` for possible result keys.
- Check types and units: `formframe tool describe --op shot --fields camera.fov_deg,fps --compact --json`. Use `actors.beats` for array fields. For constraints and detail, use `--full` or drop `--compact`.

## Run a job
Use UTF-8 JSON with an `op` or a job script. Paths are relative to the job file, or the working directory for stdin (`-`). Default space is +Y up, +Z forward, meters. Field units take precedence.

```sh
formframe submit --dry-run --json job.json
formframe submit --summary shot-report.json --json job.json
formframe make-model eval model.mm -o model.glb --summary model-report.json
```

Dry runs check the plan. Use fresh output paths to preserve originals. Jobs share one automatically started daemon, including `--standalone` and `stream`. Saved inputs and retained rows belong to each stream. Resource flags only configure the daemon at startup. Use distinct output paths for concurrent jobs and reuse unchanged model paths for cache hits.

For shot and make-model jobs, prefer `--summary FILE`. It prints a short response and saves the full original JSON to FILE, a fresh path relative to the working directory. Read needed fields from FILE instead of rerunning. With `--dry-run` it prints the short plan and does not write FILE.

## Read results
Check exit status and `error`, then inspect `result`, warnings and `adjusted`. `metrics` reports resource use. A successful command can report failed QA. The short response is not the full result: check warnings in the saved file. Check actual outputs and measurements. Missing or null values are unknown. Apply proposed changes separately.
