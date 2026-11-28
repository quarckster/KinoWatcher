# abr-sim

Plays a real kino.watch film's segment sizes (`data/kino-film.csv`: the
first 31 minutes of a 4K HDR film in all four variants, plus its AAC audio)
over network traces with each ABR algorithm and compares them.

    cargo run --release -p abr-sim --target x86_64-unknown-linux-gnu
    cargo run --release -p abr-sim --target x86_64-unknown-linux-gnu -- --only busy-4 --seeds 1 --log
    cargo run --release -p abr-sim --target x86_64-unknown-linux-gnu -- --set switch=1,reserve=90
    cargo run --release -p abr-sim --target x86_64-unknown-linux-gnu -- --traces DIR

Algorithms: `hls.js` (a model of hls.js 1.7's rule with the web app's 30 s
buffer), `mpc-30s` (ours with the same 30 s buffer and no segment
replacement), `mpc` (ours: 600 s / 96 MB buffer, replacement), `mpc+hint`
(as `mpc`, starting from a remembered bandwidth).

Without `--traces` it generates eight one-hour traces per seed: fiber-50,
dsl-8, busy-4, slow-2, wifi-dips, long-drop, outages and hotspot. A trace
file has one `seconds megabits-per-second` pair per line (Pensieve's
format) and loops if the film outlasts it.

Model: each video segment is one request (round-trip time, then bytes at
the trace's rate), followed by its audio; playback starts after the first
segment and stalls when the buffer runs dry. QoE is Pensieve's linear one
per segment: advertised Mbps − 4.3 × (stall + startup seconds) − |Δ Mbps|.
