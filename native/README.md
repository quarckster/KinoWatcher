# Native experiments (Rust)

Rust code for the TV itself, separate from the web app. For now: `ndl-probe`,
which tests LG's NDL DirectMedia (the low-level decoder API moonlight-tv uses)
on webOS 4.

## Toolchain

- Rust target `armv7-unknown-linux-gnueabi`. The TV is 32-bit ARMv7 with the
  **softfp** ABI (`/lib/ld-linux.so.3`), so not `gnueabihf`.
  `rustup target add armv7-unknown-linux-gnueabi`
- Linker and sysroot: the webOS homebrew SDK (openlgtv/buildroot-nc4,
  `arm-webos-linux-gnueabi_sdk-buildroot-x86_64.tar.gz`), unpacked in
  `../toolchain/` (gitignored) and relocated once with its `relocate-sdk.sh`.
  It includes the NDL headers (`usr/include/libndl-media`).
- `.cargo/config.toml` points cargo at that linker, so `cargo build --release`
  in this directory cross-compiles.
- The SDK's glibc is 2.12 (the TV has 2.24). Rust's std needs `getauxval`
  (glibc 2.16+), so `ndl-probe/src/compat.rs` defines it.

## ndl-probe

`ndl-probe/package.sh` builds a native-app IPK
(`target/com.kinowatcher.ndlprobe_<ver>_arm.ipk`); install it like the web app.

NDL registers on the Luna bus, so it only works for a process the app manager
knows: a copy run from `/tmp` fails (`LSRegisterPubPriv FAILED`). Launched as
an app it gets its parameters as argv[1] JSON and logs to `/tmp/ndl-probe.log`:

    luna-send -n 1 luna://com.webos.applicationManager/launch \
      '{"id":"com.kinowatcher.ndlprobe","params":{"mode":"open"}}'

But the app runs in LG's jail, and on this SoC (k5lp) the jail lacks
`/dev/rtkmem`: video opens, while any audio open segfaults in `libkadaptor`
(ss4s treats this as a broken jail and disables NDL). Running the installed
binary as root outside the jail works:

    APPID=com.kinowatcher.ndlprobe \
      /media/developer/apps/usr/palm/applications/com.kinowatcher.ndlprobe/ndl-probe av:aac2:1

Modes: `play:…` (see below), `open` (video at 1080p/4K with source types 1–4, then audio),
`audio:<pcm|aac2|aac6|ac3>[:<no-delay mode>]`, `av:…` (video first, then audio).

Findings so far (webOS TV Lite 4.10.2, k5lp):

- Init, video open (1080p and 4K) and audio open (PCM, AAC 2/6 ch, AC3 6 ch) all
  succeed outside the jail.
- NDL v1 only documents H.264 video; ss4s (moonlight-tv's media layer) only
  offers H.264 on webOS 4. The open call accepts any source value.
- `play:<dir>[:<source>[:<delay s>]]` feeds real HLS4 segments (fMP4 or TS
  video, TS/ADTS audio) in real time. With 30 s of 1080p HEVC Main10 (source 1
  and 2): every frame accepted, 0 frame callbacks, no picture; the AAC 5.1
  audio played. So NDL on this TV doesn't decode HEVC. (The probe has no window
  of its own, so a visible picture also needs a foreground surface.)
