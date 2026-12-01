# KinoWatcher

An unofficial [kino.watch](https://kino.watch) app for LG webOS TVs, made for
the TV remote.

KinoWatcher is an independent project. It is not affiliated with, endorsed by
or supported by kino.watch or LG Electronics; their names are used
only to say what the app works with. It plays only what your own kino.watch
subscription gives you access to.

You need a kino.watch subscription and a rooted TV with
[Homebrew Channel](https://github.com/webosbrew/webos-homebrew-channel).
Tested on an LG 43UM7100PLB (webOS 4.5); other webOS 4 TVs may work but are
untested.

## Features

- Sign in with a code shown on the TV.
- Home rows as on the site, catalogue sections, filter, search, collections,
  TV channels, "I'm watching", history and bookmarks.
- Series with seasons and episodes; mark episodes watched.
- The player:
  - KinoWatcher's own player plays 4K HDR and adapts the quality to your
    connection. Where it can't run, the TV's browser plays the video instead.
  - Choose the dub, subtitles and quality; your choice is remembered for
    each title.
  - 5.1 sound, and switching between stereo and 5.1 dubs without a pause.
  - Skip intro, and the next episode starts by itself.
  - Your progress is saved to kino.watch, so you can continue on any device,
    or start again from the beginning.
- English, Russian and Ukrainian.

## Build and install

You need Node.js and kino.watch API client credentials.

```sh
npm install
cp .env.example .env.local   # fill in the API client credentials
npm run package
```

This makes `out/com.kinowatcher.app_<version>_arm.ipk`. Building the native
player needs the webOS toolchain (see [native/README.md](native/README.md));
without it you get `_all.ipk`, which plays through the TV's browser only.

Install the IPK with
[webOS Dev Manager](https://github.com/webosbrew/dev-manager-desktop), or from
the command line:

1. In Homebrew Channel → Settings, enable SSH (`root@<tv-ip>`, key-based).
2. Register the TV once:
   ```sh
   npx ares-setup-device --add tv --info "{'host':'<tv-ip>','port':'22','username':'root','privatekey':'~/.ssh/id_rsa'}"
   ```
3. `npm run deploy` installs and starts the app.

## Remote control

| Where | Key | Action |
|---|---|---|
| Anywhere | ◀ at the left edge | side menu (sections, log out) |
| Anywhere | Back | close the menu or panel, go back; on Home, press twice to exit |
| Section grid | Back deep in the grid | jump to the top |
| Episodes | Yellow | mark the focused episode watched / unwatched |
| Player | ◀ ▶ | seek ±10 s (hold to go faster) |
| Player | OK | show controls, or press Skip intro / Next episode |
| Player | ⏯ ⏪ ⏩ ⏹ | play/pause, seek, stop |
| Player | Red / Green / Yellow | dub / subtitles / quality |
| Player, controls shown | Back | hide controls (Back again exits) |

The Magic Remote pointer works too.

## Development

See [docs/development.md](docs/development.md).

## License

KinoWatcher is free software: you can redistribute it and/or modify it under
the terms of the GNU General Public License as published by the Free Software
Foundation, either version 3 of the License, or (at your option) any later
version. See [LICENSE](LICENSE).
