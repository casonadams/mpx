# Changelog

## [0.6.1](https://github.com/casonadams/mpx/compare/v0.6.0...v0.6.1) (2026-12-19)


### Features

* **cli:** start the shared server from native mpx ([53d0681](https://github.com/casonadams/mpx/commit/53d068174c841da877501208ee5c7f4353268b69))
* **desktop:** add a local theme picker and match workspace colors ([517cf45](https://github.com/casonadams/mpx/commit/517cf456e42660f5789f3bb7a8cf676f417cde56))
* **desktop:** align the Mac workspace, settings, and shortcuts with Rex ([5210412](https://github.com/casonadams/mpx/commit/5210412d6e19226108ca93283a112c23dce63906))
* **desktop:** bundle walh-shell themes ([2def78f](https://github.com/casonadams/mpx/commit/2def78f3f2dbec8636b3b46ea77455d9aa2fc737))
* **rex:** show labeled connection addresses ([adc8a99](https://github.com/casonadams/mpx/commit/adc8a993789e337de0d535320a31c358ca00d80d))
* **server:** unify native sessions and add a server-only tray ([89570ae](https://github.com/casonadams/mpx/commit/89570aec72609cc6bfc8e45c5868e0266cbf945a))
* **tui:** attach to remote mpx from the native host picker ([5f1cca9](https://github.com/casonadams/mpx/commit/5f1cca9ddd19066bbb7301a832a8f972c54c9212))
* **workspace:** polish desktop tabs, activity and clipboard sharing ([1b0a0a9](https://github.com/casonadams/mpx/commit/1b0a0a96873bc2c2e63f74490b5e161d9e5b0dfa))


### Bug Fixes

* **ci:** exercise the server tray on Windows ([1488b06](https://github.com/casonadams/mpx/commit/1488b06fb6b77c13ddc45112d415767a522ee309))
* **ci:** stabilize PTY and focus regression tests ([6a7cc08](https://github.com/casonadams/mpx/commit/6a7cc087c775521a4355a261102b97c0a306f22f))
* **ci:** synchronize terminal and desktop regression fixtures ([b9496f8](https://github.com/casonadams/mpx/commit/b9496f84fc760667099ace678fcf1905cc538e10))
* **ci:** wait for terminal disconnect before testing replay ([dd04a12](https://github.com/casonadams/mpx/commit/dd04a12ceaf603bcb52208377971b0e32137ff83))
* **ci:** wait for the interactive shell before checking PTY input ([11a01e9](https://github.com/casonadams/mpx/commit/11a01e94c2306512ac18027ef1f19edb163b8ec9))
* **desktop:** keep Enter in the active picker and stabilize pane tests ([8d3b2bb](https://github.com/casonadams/mpx/commit/8d3b2bb46533b89a648e66172f20da406ce95ef8))
* **desktop:** keep Enter working while split panes take focus ([3d13f06](https://github.com/casonadams/mpx/commit/3d13f065720d17a49b165a63b2488fc550b2d4c6))
* **desktop:** match the bundled Walh terminal palettes ([758fb63](https://github.com/casonadams/mpx/commit/758fb634dcab3e3c023c6b94d7b719c779ff9d75))
* **desktop:** preview themes in running panes and restore input on startup ([c14f18a](https://github.com/casonadams/mpx/commit/c14f18a5e56551c9f373b20466c274db4bda1b27))
* **desktop:** wait for tray focus and stabilize native CI ([1e66af4](https://github.com/casonadams/mpx/commit/1e66af4f1d11bda85f930bcd7f0c7467acc2813e))
* **layout:** balance default pane splits across clients ([c182def](https://github.com/casonadams/mpx/commit/c182def9008d619012a9a682fc972eeb470b3e77))
* **rex:** balance default splits across clients ([2c058fc](https://github.com/casonadams/mpx/commit/2c058fc5a89300e84565ba2b257446129434f80e))
* **rex:** keep mobile resize ownership in standalone TUI sessions ([9a10bf6](https://github.com/casonadams/mpx/commit/9a10bf6ad4e2eb1ec659dd370fdf8010cd433abb))
* **rex:** preserve mobile pane size while native viewers are attached ([246692e](https://github.com/casonadams/mpx/commit/246692e8e62f3d2cd179e2bce2ed8d94aafb707e))
* **shell:** fall back to the account login shell ([4b9f3f8](https://github.com/casonadams/mpx/commit/4b9f3f83dba490c1f5a62f83cbd4f0555119761e))
* **tui:** wait one second before showing which-key ([3b9617a](https://github.com/casonadams/mpx/commit/3b9617ac18b9f172f180a569181ae64f90109736))

## [0.6.0](https://github.com/casonadams/mpx/compare/v0.5.0...v0.6.0) (2026-12-16)


### Features

* add desktop preferences, tray controls and a portable mpx build ([8881bb1](https://github.com/casonadams/mpx/commit/8881bb18f9a6b3059ab394b8c7b73d5b5edb75aa))

## [0.5.0](https://github.com/casonadams/mpx/compare/v0.4.1...v0.5.0) (2026-12-15)


### Features

* add Rex-compatible SSH sessions and a native NSH desktop ([f3aa362](https://github.com/casonadams/mpx/commit/f3aa362662e9a58da1f42a1ee7a408be0b325b76))


### Bug Fixes

* keep Linux PTY setup and Rex tests portable ([bc83b33](https://github.com/casonadams/mpx/commit/bc83b33aa6b2e81f7923c7f39f792b12e7f6b861))


### Miscellaneous Chores

* release 0.5.0 ([9ee700a](https://github.com/casonadams/mpx/commit/9ee700ad910eeaa2b0fa64db2b00222bdc2cd667))

## [0.4.1](https://github.com/casonadams/mpx/compare/v0.4.0...v0.4.1) (2026-12-09)


### Features

* **cli:** append panics to panic.log in the state directory ([b57ed8e](https://github.com/casonadams/mpx/commit/b57ed8e3175f21548496e0c6bfadec291ab1f288))
* **config:** add logging option, off by default, gating the session log ([e9f86d0](https://github.com/casonadams/mpx/commit/e9f86d08f98e731c133a04f1ad2c5c68fe3053fe))
* **tui:** add opt-in daemon pane rendering ([6702398](https://github.com/casonadams/mpx/commit/670239829084b3c17424d30b8ee1c5a74e41cfc1))
* **website:** rebuild the mpx homepage with Native Shell ([e5ef512](https://github.com/casonadams/mpx/commit/e5ef512449a059545758296162dd5bb43f649f48))


### Bug Fixes

* address audit findings across vt, tui, daemon, node, config and cli ([e9adbfb](https://github.com/casonadams/mpx/commit/e9adbfb7eb8e4112dd580170310c7a7af260e49a))
* **ci:** clear the warnings that build.warnings = deny turns into errors ([ae5a9bf](https://github.com/casonadams/mpx/commit/ae5a9bf8372cf694c722e1983fe8f348af48b748))
* **ci:** restore Windows checks and patch serde_json ([4c06fdb](https://github.com/casonadams/mpx/commit/4c06fdba55991075571d2b91d892bb681f06d16d))
* **ci:** run Windows tests on 4 threads and fix a hook-marker race ([48f6bbd](https://github.com/casonadams/mpx/commit/48f6bbdc394d715e3806b6e340ea50b729c6ded6))
* **daemon:** bound output relayed to a stalled session ([60af618](https://github.com/casonadams/mpx/commit/60af61894d0f713cbdfe781482280d67a2d843c2))
* **daemon:** drop wait-for waiters of disconnected clients ([0fc20d8](https://github.com/casonadams/mpx/commit/0fc20d86f8fa3731479c38170f5af76a90bb6571))
* **daemon:** prune closed subscribers waiting for a pane ([f4bbe2e](https://github.com/casonadams/mpx/commit/f4bbe2e985a1db8efe03eb034fd89c80a85ef31c))
* **import:** preserve child command options in tmux bindings ([73de6c1](https://github.com/casonadams/mpx/commit/73de6c1eb07e901894cf46f2b8e0abc158bcc239))
* **node:** hold a Windows pane's input until ConPTY's startup query is answered ([bda3510](https://github.com/casonadams/mpx/commit/bda3510cbd86f63675c484ad2936c90c5465b9f6))
* **protocol:** cap the length of a JSON line a peer may send ([feaa05a](https://github.com/casonadams/mpx/commit/feaa05aa3a0e0b7f341885c9645fcd223048ced8))
* **tui:** bound Unix terminal output backpressure ([a1e2f70](https://github.com/casonadams/mpx/commit/a1e2f7071c9abafd8f26412e21a547f2ff8395a4))
* **tui:** eliminate overlay clear-before-redraw flicker ([4248b82](https://github.com/casonadams/mpx/commit/4248b82b04ea55e12ce699aa1136963e25645c6c))
* **tui:** log layout request failures before exiting ([ea84ba5](https://github.com/casonadams/mpx/commit/ea84ba582efa9249bafdd1c29bd872f21a638845))
* **vt:** bound pending alerts and drain them on the live pane screen ([532bfc5](https://github.com/casonadams/mpx/commit/532bfc52ac542a94994ad0fc34320469ce3446ad))
* **vt:** keep alternate-screen scrolling out of history ([111d5c4](https://github.com/casonadams/mpx/commit/111d5c410676133bf2d7a866f1349ec7f09b7c48))
* **vt:** unicode widths, xterm conformance gaps, layout-sized spawns, live-screen captures ([525fb34](https://github.com/casonadams/mpx/commit/525fb347376d3e7abf84402d1c56459b3a4abfe7))


### Performance Improvements

* **buffer:** copy the saved scrollback tail once ([bedda76](https://github.com/casonadams/mpx/commit/bedda7636ca5d6aee85c439c6a351d048bf72ef7))
* **buffer:** give up on an escape sequence that never ends ([fe96f6b](https://github.com/casonadams/mpx/commit/fe96f6bb8726a605d14cd079ab3c9c7875ee2fed))
* **cli:** reuse the layout already fetched by resize-pane -x/-y ([2d1025a](https://github.com/casonadams/mpx/commit/2d1025ae9f963d86ce30e31d831690a8a551131d))
* **daemon:** ask every window's pane for its label concurrently ([37e4df3](https://github.com/casonadams/mpx/commit/37e4df3d3d76a6621f8f0f14ebb661ee5a6fab56))
* **daemon:** batch JSON event writes and serialize messages without a String ([9028e94](https://github.com/casonadams/mpx/commit/9028e9463eb439662946dcaa8ed75f69816477db))
* **daemon:** clone a fanout event only for subscribers that take it ([a508b01](https://github.com/casonadams/mpx/commit/a508b01f82bd17334067c91f286237a6b0edbbe3))
* **daemon:** expire and evict idempotency keys from an ordered queue ([2cf34db](https://github.com/casonadams/mpx/commit/2cf34dba4c07c7ee0954a6b3f21487daf91b8cdf))
* **daemon:** look up resume session ids on the blocking pool ([34b0659](https://github.com/casonadams/mpx/commit/34b0659ed39f54558c1f47be22d9dd5783e03762))
* **daemon:** replay saved scrollback on the blocking pool when restoring ([579e432](https://github.com/casonadams/mpx/commit/579e432c1ade2e6519351e503153d0d5e7a82c25))
* **daemon:** write session snapshots on the disk writer thread ([d1377f4](https://github.com/casonadams/mpx/commit/d1377f4c8a2f32ae56d32dda3182eaa17f5a2bd7))
* **daemon:** yield pane output while a terminal is attached ([ca6aea4](https://github.com/casonadams/mpx/commit/ca6aea4201155a482669417e25092495e52b28f6))
* **format:** match globs without exponential backtracking ([6c47313](https://github.com/casonadams/mpx/commit/6c47313ceac070c6eec64f81958aa5cefb0e0eba))
* **layout:** count and locate panes without listing every leaf ([ec06aca](https://github.com/casonadams/mpx/commit/ec06aca97a8ee239c783daec641a526308ead0ab))
* **node:** back off while a blocked pane reader polls ([ca0ea7d](https://github.com/casonadams/mpx/commit/ca0ea7d8bcd56c6e9196e3fd6b37f145778e6e51))
* **node:** cap the text a match wait rescans ([50178c2](https://github.com/casonadams/mpx/commit/50178c2c59385db029012d4cc86e86b1185501eb))
* **node:** save a pane's scrollback only once enough has changed ([5696257](https://github.com/casonadams/mpx/commit/5696257d594af2c378a8ef5835c5bc08465017ce))
* **protocol:** share pane output data between subscribers instead of copying it ([414fe90](https://github.com/casonadams/mpx/commit/414fe90461185abcb06743a55e5721096f12b6fb))
* **tui:** catch up once per batch of lag events ([3c41496](https://github.com/casonadams/mpx/commit/3c414963416c1bb1c5fdbb4b60940c5753d3cd0a))
* **tui:** find uncovered pane-area cells with a coverage mask ([c28882f](https://github.com/casonadams/mpx/commit/c28882f13ce7333a4e540d929ca7c65e5cf4c63d))
* **tui:** load tree sessions concurrently and time out slow daemons ([37a59cd](https://github.com/casonadams/mpx/commit/37a59cd8bb236ca766b5bb22e7e9806c72e535d4))
* **tui:** palette reloads sessions only on its sessions tab and renders without cloning items ([bfdaa54](https://github.com/casonadams/mpx/commit/bfdaa54366388f8dc969341a686406768f1a933d))
* **tui:** read single cells for word motions instead of whole history rows ([19313ca](https://github.com/casonadams/mpx/commit/19313caea5891f9c181eb23cba9bb94740c4cd84))
* **tui:** rebuild warm scrollback less often and cancel abandoned builds ([029a1f7](https://github.com/casonadams/mpx/commit/029a1f73ffb235551b7553371a9b4526b833ab17))
* **tui:** reload the clients overlay at most every few seconds ([69e330f](https://github.com/casonadams/mpx/commit/69e330f89652f262f24f7444924646341c90625d))
* **tui:** resolve a divider cell's glyph in one pass over the dividers ([5e1193a](https://github.com/casonadams/mpx/commit/5e1193a9718d5378b89581b8de960db5e99b9461))
* **tui:** send extra status rows only when they change ([d74adbf](https://github.com/casonadams/mpx/commit/d74adbffb37e1f21e246be5fce221e1ac1bcfa4b))
* **tui:** skip unchanged pane rows ([1b42844](https://github.com/casonadams/mpx/commit/1b428444cf0e70b60bd0be82489abfa8164cf7a7))
* **vt:** buffer a DCS only while it can still be a passthrough ([aa2503f](https://github.com/casonadams/mpx/commit/aa2503f4269cf5fad76fa21e298a62f89eaf64e6))
* **vt:** shift columns under left/right margins without allocating ([817aad6](https://github.com/casonadams/mpx/commit/817aad6636ac5af7e88cc60155d7b8df5aded7f0))
* **vt:** size history row runs exactly when a line scrolls off ([7efb2a5](https://github.com/casonadams/mpx/commit/7efb2a5b6ac276f71ae157ae0a83918507a6960d))
* **vt:** write SGR sequences without temporary strings ([8b5dc54](https://github.com/casonadams/mpx/commit/8b5dc54f614474bd3d2e9c552a8ceb52a208c9ce))
* **website:** generate static pages from Rust ([fc70d78](https://github.com/casonadams/mpx/commit/fc70d787044f5c08fbb2e668c4c80b5882a22bfa))

## [0.4.0](https://github.com/casonadams/mpx/compare/v0.3.2...v0.4.0) (2026-11-23)


### Features

* **daemon:** restore pane scrollback after a crash or reboot ([ddb23b3](https://github.com/casonadams/mpx/commit/ddb23b344aa2d5be5b986280ca4be2f96eee5c99))


### Bug Fixes

* **tui:** enter copy mode from the wheel as copy-mode -e does ([db3c288](https://github.com/casonadams/mpx/commit/db3c28882cb6802a9a75127a80c3146de2f618b0))

## [0.3.2](https://github.com/casonadams/mpx/compare/v0.3.1...v0.3.2) (2026-11-22)


### Bug Fixes

* **cli:** give a split pane its resize-pane -x/-y size by moving its borders ([b45643f](https://github.com/casonadams/mpx/commit/b45643fb691fc9bcd5970643f0d980eb9d2d6906))
* **daemon:** lay the window out again when activity changes its size ([832b54d](https://github.com/casonadams/mpx/commit/832b54dcf01b807ffbc20c645a43ab681a3183bd))
* **daemon:** let only attached terminals pace pane output ([23bb173](https://github.com/casonadams/mpx/commit/23bb173abb601f454ad1637c0dbcaf6d6f2c844e))
* **node:** log a split UTF-8 character only once it completes ([c4e7f85](https://github.com/casonadams/mpx/commit/c4e7f85d00ebe86f07bb620210751080d78fb3da))
* **node:** pace task pane output like terminal pane output ([316f810](https://github.com/casonadams/mpx/commit/316f81097db83f95d505d925ee1df18a8753435b))
* **tui:** clear a message when its display time ends ([6febac5](https://github.com/casonadams/mpx/commit/6febac54f0249c1fc786e012dbe84df535e5b2ab))
* **tui:** draw popup output without waiting for a key or tick ([84b456d](https://github.com/casonadams/mpx/commit/84b456da4bbd38c2aaaff6c412fec4eaa7662989))
* **tui:** drop pane history built for another process, size or session ([66e057f](https://github.com/casonadams/mpx/commit/66e057f70d6cb5819bf854f767b3bfe78e06b262))
* **tui:** give a shown pane resized elsewhere its size back on the next tick ([5c98608](https://github.com/casonadams/mpx/commit/5c98608b63a9d2a43158d9be515e7a5cddb1dab1))
* **tui:** keep reprinted rows from leaving stale cells or covering the prompt ([f3c2809](https://github.com/casonadams/mpx/commit/f3c28093830ce0eb190ddaddd5b4702858a2a81d))
* **tui:** pass the focused pane's cursor shape to the terminal ([068139b](https://github.com/casonadams/mpx/commit/068139bdaa514622316cb6e608cc3e42019a263e))
* **tui:** redraw the status row once chrome over it closes ([715699a](https://github.com/casonadams/mpx/commit/715699a8300dc6ac8e471631db6fa74b51782b26))
* **tui:** scroll the pane under the pointer with the wheel ([a59f650](https://github.com/casonadams/mpx/commit/a59f650a120a9ac45826ecc56e1cc99face879c0))
* **tui:** size a zoomed pane to the window so clients stop resizing it in turn ([9b9e4af](https://github.com/casonadams/mpx/commit/9b9e4af3794361d6a2340996c862d3e05430acd0))
* **vt:** make ED 3 clear scrollback instead of the screen ([68ebd1c](https://github.com/casonadams/mpx/commit/68ebd1cbef3f3613c6c660e632cac095da9170b9))
* **vt:** render DEC special graphics line drawing ([ff3a6a5](https://github.com/casonadams/mpx/commit/ff3a6a5f993f1fb4c327ad94361fcbe99f32282b))


### Performance Improvements

* **daemon:** pace pane output that waits on a busy session ([953f23f](https://github.com/casonadams/mpx/commit/953f23f6634f2016582762465b6382944fdaba87))
* **node,tui:** resize screens in place when a log replay would match ([662373d](https://github.com/casonadams/mpx/commit/662373d57632f2ca4ea8c69cec3923538b830c0d))
* **tui:** catch up on missed output after a lag instead of rebuilding panes ([6802d84](https://github.com/casonadams/mpx/commit/6802d840f0dbe871372482cce9c109683aa5fa04))
* **tui:** handle a burst of terminal resizes at its last size ([d645a11](https://github.com/casonadams/mpx/commit/d645a115e55b73c4e3c635c85034d3e75f2e48f4))
* **tui:** report client activity once a second instead of before every key ([d075464](https://github.com/casonadams/mpx/commit/d075464422c9aa49bd78cb378e620e9406e3f7f5))

## [0.3.1](https://github.com/casonadams/mpx/compare/v0.3.0...v0.3.1) (2026-11-09)


### Features

* **layout:** focus the most recently used pane on close and directional moves, as tmux does ([7817f46](https://github.com/casonadams/mpx/commit/7817f46dc25beecc6d4c630b86f9250520c2ab64))
* **resume:** find rho sessions by terminal and continue with -c ([88e0bfd](https://github.com/casonadams/mpx/commit/88e0bfdcbf8e9342cf56e546a19b28d624906d26))


### Bug Fixes

* **daemon:** keep an unnamed pane from taking a restored pane's name ([cfdeb6b](https://github.com/casonadams/mpx/commit/cfdeb6b5aa1fad6d6d7515848dfe1c8329b8b5da))
* **scrollback:** keep the lines scrollback_lines asks for, in the daemon log and the TUI copy mode ([5dce2a7](https://github.com/casonadams/mpx/commit/5dce2a7a010105dc5884c825db6d064914374511))
* **vt:** keep the scrolled-off row count when a terminal reset keeps scrollback ([58845b7](https://github.com/casonadams/mpx/commit/58845b7b14ae24fa4375e1079652591c32e7f259))


### Performance Improvements

* **daemon,node:** cache process probes, query panes concurrently, cheaper output fan-out ([c7fbc83](https://github.com/casonadams/mpx/commit/c7fbc83104d6f084500ebaefbdc1da3cc22060e6))
* **node:** compute history_size from the live screen and count ring newlines on slices ([f765d74](https://github.com/casonadams/mpx/commit/f765d74ac6c4633fbfcc54195d1850b08949d58c))
* **node:** incremental wait matching, replay and fewer output copies ([d9c4179](https://github.com/casonadams/mpx/commit/d9c4179789186c0fea2e12154bb1def3d161cee4))
* **tui,node:** keep pane resizes from replaying the whole log ([e485525](https://github.com/casonadams/mpx/commit/e485525bec0775b75614cdf57059fe06b1c80acb))
* **tui:** build scrollback ahead of copy mode ([c396857](https://github.com/casonadams/mpx/commit/c396857488bf2db969bf38e2f4370a8ff02a38ce))
* **tui:** open copy mode at once on a wheel scroll and load its history in the background ([ed9d6ac](https://github.com/casonadams/mpx/commit/ed9d6ac4fd0dc820bd0f8c5d1df7db764dd88ab5))
* **tui:** skip scrollback rebuild when a drag starts copy mode ([c576499](https://github.com/casonadams/mpx/commit/c576499adf01e22c9e176c27d6ca8a0b1f0a689b))
* **vt,node:** skip idle waiter checks and avoid a copy in line_text ([34394c0](https://github.com/casonadams/mpx/commit/34394c07e85685b3a29e79f02bad5a6b73e6eb89))

## [0.3.0](https://github.com/casonadams/mpx/compare/v0.2.0...v0.3.0) (2026-11-06)


### ⚠ BREAKING CHANGES

* **protocol:** a client and a daemon on different protocol versions refuse each other at handshake. After upgrading, stop the running daemon with `mpx kill-server` and start it again; session restore brings the layout back.
* **status:** the status line defaults are tmux's, as format strings
* **style:** dim inactive panes toward black instead of desaturating
* **config:** inactive panes are not desaturated by default
* tmux_compat is no longer a config key, the daemon protocol version is 8, and tmux-only prompt commands are gone.

### Features

* **agents:** add antigravity and opencode as built-in harnesses ([50342dd](https://github.com/casonadams/mpx/commit/50342dd71d36b52ed6e2b393f00e1a83f7fe1915))
* **agents:** add first-class lifecycle hooks and --hook-dir for rho ([0f128ac](https://github.com/casonadams/mpx/commit/0f128ac9c593556d897f6277d552463dd4c0709e))
* **agents:** agents sidebar and peer awareness ([abc7725](https://github.com/casonadams/mpx/commit/abc77252a69695483525b6384cb13363c91d387c))
* **agents:** oh-my-pi gets the same agent awareness as Claude Code ([9e20838](https://github.com/casonadams/mpx/commit/9e20838fd7c24dd249828bfc51dd2daedad5e386))
* **clients:** register attached clients and manage them from the CLI and TUI ([a17d4cf](https://github.com/casonadams/mpx/commit/a17d4cf31a134272093c7a4ea9dee3a3eafceeec))
* **config:** inactive panes are not desaturated by default ([af60329](https://github.com/casonadams/mpx/commit/af603297a34c1276e2b88209be0c23e61f90f934))
* **config:** restore omp sessions with --restore ([4924804](https://github.com/casonadams/mpx/commit/49248042a3c507eb91cb17e0e40a63ac47f53dff))
* **copy:** copy-mode marks (set-mark/jump-to-mark), rectangle-on/off, next/previous ([d5c901f](https://github.com/casonadams/mpx/commit/d5c901fb0cb79c055e93bd3a08263479ae233d4c))
* **daemon:** capture-pane, paste-buffer and set/show-environment ([b67e7b1](https://github.com/casonadams/mpx/commit/b67e7b18d81a3cda43389b9163b661f4beb94ecb))
* **format:** add session_id, session_created and start_time ([a911c4f](https://github.com/casonadams/mpx/commit/a911c4f9b1fc27c045b66e66458ce6b955b64ec4))
* **format:** pass the session's times and attach count to #{S:} loops ([d81c70d](https://github.com/casonadams/mpx/commit/d81c70d17fda39ac4c56617ab360a751f1f12db2))
* **keys:** forward kitty flags 2, 4, 8 and 16 to panes ([a158e97](https://github.com/casonadams/mpx/commit/a158e97bdb6bc47b021b8765b4fbc945c18e9223))
* **keys:** runtime bind-key/unbind-key/list-keys, set-hook, chained commands, %if in source-file ([8920e47](https://github.com/casonadams/mpx/commit/8920e4768c39d5439fd6cf36a064e282199b4520))
* **keys:** tmux default key table (rotate, display-panes, clock, buffers, layouts, arrows), overlays, rotate/respawn/find-window ([e5504ce](https://github.com/casonadams/mpx/commit/e5504ce121134fbf18be5a948377d5151159a761))
* **mcp:** mpx_agent_prompt returns the agent's answer, never types into a waiting agent ([9142908](https://github.com/casonadams/mpx/commit/914290886b9e20f8221134d482aff89e1e9fc591))
* **mouse:** right-click menus and middle-click paste ([d6e3189](https://github.com/casonadams/mpx/commit/d6e31897ea9892db5dc4e8cbc20dadfa56decd64))
* **options:** tmux options take effect (base-index, mouse, status line, mode-keys, synchronize-panes, monitors, defaults...) ([e0d4cda](https://github.com/casonadams/mpx/commit/e0d4cda17e51e21e708128269e89d023fe4280cf))
* **panes:** join/move-pane, respawn-pane/window, rotate/swap/move-window, -Z forms ([d5c901f](https://github.com/casonadams/mpx/commit/d5c901fb0cb79c055e93bd3a08263479ae233d4c))
* **panes:** turn a pane's input off with select-pane -d and -e ([100656d](https://github.com/casonadams/mpx/commit/100656d46c0213ed649b87ed31adb97d82bbc499))
* **protocol:** group requests and bump the wire protocol to 16 ([a8784d1](https://github.com/casonadams/mpx/commit/a8784d1552cf9dc4c0b75439aa25d9dc853acf81))
* redraw at once on layout changes, keep pane input modes ([180b15c](https://github.com/casonadams/mpx/commit/180b15cfa89ed8ddd46525b3203351427e1e37bd))
* **restore:** resume a tool that ran in a shell inside a fresh shell ([0b2019b](https://github.com/casonadams/mpx/commit/0b2019babe8cc8b198772d22bf4382f3ad8c40f2))
* **script:** run every daemon-side command in hooks, add hook events ([e86e2f9](https://github.com/casonadams/mpx/commit/e86e2f9dcc393ce66cf3f31d15a6dab34b15f54a))
* **script:** run-shell, if-shell, wait-for, set-hook, show-hooks, command-alias and source-file %if ([180b899](https://github.com/casonadams/mpx/commit/180b8996c9f84f60906ee4af03850a6cc552a6fa))
* **status:** the status line defaults are tmux's, as format strings ([97d166a](https://github.com/casonadams/mpx/commit/97d166a0c5eec3b0802028b167015864618f1f3f))
* **style:** dim inactive panes toward black instead of desaturating ([b8515ce](https://github.com/casonadams/mpx/commit/b8515ce0470f46c849a3e258b62def71f4e38a71))
* **style:** dimming follows palette changes a theme switcher makes ([caa60ca](https://github.com/casonadams/mpx/commit/caa60cacb13c5d6e75028cd8d67e6cc61fba2b1b))
* **term:** focus events, extended keys, popups and menus, outer-terminal titles and bells ([c08aeee](https://github.com/casonadams/mpx/commit/c08aeee90015da7da18f2bd02b846d7de42f6f45))
* tmux-compatible shim, session 0, restore-on-start, desaturating inactive panes ([7bbfb55](https://github.com/casonadams/mpx/commit/7bbfb552bfee58d05317837c8020fbb8b8699585))
* **tmux:** display-popup, copy-mode commands and key tables, daemon-side zoom, command-prompt templates, confirm-before ([2c5e005](https://github.com/casonadams/mpx/commit/2c5e005ab0aa39c7d6246dd665ba7d69cd891e54))
* **tui:** add active/inactive style templates, passthrough forwarding, and pane swap ([4522800](https://github.com/casonadams/mpx/commit/4522800e7484020a48379ab6bcad153b3fd0eae0))
* **tui:** add unified command palette via Ctrl-Space ([ca010e3](https://github.com/casonadams/mpx/commit/ca010e35e981aa5d2d60b788b4f112c5f90263e1))
* **tui:** agents rail, tmux layouts and mouse resizing ([26a8029](https://github.com/casonadams/mpx/commit/26a802909792fa8696a17a5d9b173e23268e8491))
* **tui:** alerts, styles, scopes, renumbering and status rows for tmux options ([ec8e701](https://github.com/casonadams/mpx/commit/ec8e701603956c976dabbdc9f30792f66deb57d3))
* **tui:** dim normal colors in inactive panes and keep faint text ([0e54fb1](https://github.com/casonadams/mpx/commit/0e54fb159d9a9ac439985401a8b8c4d84d67c524))
* **tui:** format loops, cursor and history variables, status row 0 override ([2bf317c](https://github.com/casonadams/mpx/commit/2bf317c5f530371c4e95dab648fb648872ca9517))
* **tui:** join-pane, swap-window, respawn-pane and find-window ([9f0f4b2](https://github.com/casonadams/mpx/commit/9f0f4b2cefa1ea680eb14160708f3e5e62a78a98))
* **tui:** load pane screens from the daemon's own screen ([0683ba3](https://github.com/casonadams/mpx/commit/0683ba337dfc572074e20fbcddf728cf0d5f8757))
* **tui:** pin copy mode scroll position on background history updates ([c05119c](https://github.com/casonadams/mpx/commit/c05119c329d3f6e27a9e677f507ddb40b1a40f00))
* **tui:** redesign agents overlay, per-pane copy mode, claude titles, vt private CSI ([fd40417](https://github.com/casonadams/mpx/commit/fd4041755a3621f62062b60efb6a9e3b5002ccd1))
* **tui:** redesign the sessions overlay ([7d83426](https://github.com/casonadams/mpx/commit/7d8342690150945831c298fcebfb90697bbc7f43))
* **tui:** remove collapsed rail, rebind drawer to prefix dot, and add window flags ([13db1f3](https://github.com/casonadams/mpx/commit/13db1f3594ce122d45af0ff97958e00011e4b079))
* **tui:** route prefix s, w, and ? to command palette tabs ([67646da](https://github.com/casonadams/mpx/commit/67646dab5e256b1f15277e4a67c66c297d9f4f39))
* **tui:** set-option and show-options for the UI options ([c7dd772](https://github.com/casonadams/mpx/commit/c7dd772a2cf68c4be56c96d2dd895cf34848d78b))
* **vt:** capture pane text from the screen and its history ([78a8149](https://github.com/casonadams/mpx/commit/78a814940810b44058708c2089b913d4631bb293))
* **windows:** link-window, unlink-window and resize-window, and attach -x ([43d48d2](https://github.com/casonadams/mpx/commit/43d48d2d5bf98b8e68a3633651971f36ac884946))


### Bug Fixes

* **ci,ipc,client:** prevent Windows test hangs with timeouts and pipe cleanup ([e96cfcb](https://github.com/casonadams/mpx/commit/e96cfcb5ec6a1ad39612324a64a3e325d23695f2))
* open PTYs one at a time, and steady the test suite ([1ccf1e7](https://github.com/casonadams/mpx/commit/1ccf1e71cc041f49a27040d7f1f776f06b1e33a5))
* **resume:** nvim fallback sources Session.vim only when it exists ([1a4dd63](https://github.com/casonadams/mpx/commit/1a4dd633fdacd5cc2cdced1e5711113ea2a5376e))
* **style:** dim ANSI colors from the terminal's own palette ([38bb52b](https://github.com/casonadams/mpx/commit/38bb52bf32579cf9e6bbbf8e467c2ff5befedf8c))
* **test:** check mouse-capture bytes only on unix ([058a210](https://github.com/casonadams/mpx/commit/058a21086596e4d2dde6210657f10e6c0e57168b))
* **test:** keep pacing and kill-pane checks independent of machine load ([b6ef869](https://github.com/casonadams/mpx/commit/b6ef869d7ef0cfa9103d29647b260b3f74713c24))
* **test:** probe a removed variable the Windows shell does not derive ([d9da17c](https://github.com/casonadams/mpx/commit/d9da17c8ad9cbeb9c0640eb47c13748fc92a03af))
* **test:** skip resume-by-foreground where processes are not identified ([cbc1517](https://github.com/casonadams/mpx/commit/cbc1517e395ce02bca2d0d098aa09394b650a315))
* **test:** use an absolute sh and a boundary-independent scrollback check ([ad5e0be](https://github.com/casonadams/mpx/commit/ad5e0beb1abc91eea906a4eb9e1c9676a4ba474e))
* **test:** use forward-slash paths in shell hook commands ([eb89d46](https://github.com/casonadams/mpx/commit/eb89d4625e5d41a94510a3d0d81f2609c1209364))
* **test:** wait for echoed text, not text before a carriage return ([94f954d](https://github.com/casonadams/mpx/commit/94f954de70221f047fce89de0edf731a2f3ee319))
* **test:** wait for the last pasted line instead of a multi-line match ([1c17e1c](https://github.com/casonadams/mpx/commit/1c17e1c87091638a03fc085beeb87e2f01abba04))
* **tui:** align palette columns, one selection bar, ellipsis for long descriptions ([5df02f5](https://github.com/casonadams/mpx/commit/5df02f5ff82ff1e3f69f20d3e6c995f88ee2f655))
* **tui:** complete display-message, move-window and rotate-window at the prompt ([270a86c](https://github.com/casonadams/mpx/commit/270a86cc6f488eb82ebfaac55b64595049cd8389))
* **tui:** freeze the copy-mode view while the pane streams ([0b6c92f](https://github.com/casonadams/mpx/commit/0b6c92ff08a1a8bb325c272b145d42c0e0de8394))
* **tui:** keep copy-mode scroll offsets and marks through a pane resize ([d3a853a](https://github.com/casonadams/mpx/commit/d3a853a0fc684aab9d052747728903c6a9ae3314))
* **tui:** keep panes live after a mouse drag and report pane focus changes ([22d6f5a](https://github.com/casonadams/mpx/commit/22d6f5a43dd8d992a7fba0a568a867c9351f78e9))
* **tui:** read the terminal's replies while writing the attach query ([3b7266e](https://github.com/casonadams/mpx/commit/3b7266e65fd58e2def3e57a6c0d3f82cf0bd4476))
* **tui:** repaint the cells a palette does not draw, so the shortcut popup does not linger ([35b7d68](https://github.com/casonadams/mpx/commit/35b7d68a46229d85d510ab9b95d91fe73b9f49b8))
* **tui:** replay a fresh attach at the pane's pre-resize size ([19ddf9a](https://github.com/casonadams/mpx/commit/19ddf9a46e0c08e509c5f3aa201176d75aae7cef))
* **tui:** session switching never ends the TUI; the prompt names its command ([cf95995](https://github.com/casonadams/mpx/commit/cf959955d2050fda46c948e8c5948a05b7dff060))
* **vt:** keep pane content bottom-anchored when rows change ([9ea255b](https://github.com/casonadams/mpx/commit/9ea255b1f40e1e053c3fb9c69964288c9fe8eaf0))
* **windows:** keep backslashes that escape nothing in prompt words ([b7dff2d](https://github.com/casonadams/mpx/commit/b7dff2dd34df5e91372c5f3c5da95db532f864b2))
* **windows:** keep unquoted backslashes that escape nothing ([91e2e7f](https://github.com/casonadams/mpx/commit/91e2e7ff5b1edc92e121cad09b4daef1e93ad8fd))
* **windows:** local time, UTC offset and path separators on Windows ([25d0c86](https://github.com/casonadams/mpx/commit/25d0c86808dcdf4fa890d108e4cd71a013e4165e))
* **windows:** one fallback shell and clear copy-pipe failures ([312ee22](https://github.com/casonadams/mpx/commit/312ee226db15b4f6708d27be5389b1a45324b1d9))
* **windows:** replay output written after a resize at the size it was written ([7d86591](https://github.com/casonadams/mpx/commit/7d86591c9b31eb1466cc0c3932887d7da4055adb))


### Performance Improvements

* 2 ms daemon readiness poll, lazily grown scrollback ring; bench kill race fix ([d999e50](https://github.com/casonadams/mpx/commit/d999e507cca4151e7372f42d7001552fddb963f9))
* render, stream and parse output faster ([6dec2f2](https://github.com/casonadams/mpx/commit/6dec2f2d885f405c9d12cec23049c975542b5d43))
* **tui:** ask the terminal for its colors only when dimming needs them ([da1b4dd](https://github.com/casonadams/mpx/commit/da1b4dd2224314f197eac6e6a280083eae6b4793))
* **tui:** catch panes up from the log instead of rebuilding them ([53b3c0c](https://github.com/casonadams/mpx/commit/53b3c0cc50c905d994112e7c3192308511cfc9fe))


### Code Refactoring

* remove the tmux shim and the surface only it reached ([54a3f67](https://github.com/casonadams/mpx/commit/54a3f6732d58ecd39e93134a0a5b515655242ca9))

## [0.2.0](https://github.com/casonadams/mpx/compare/v0.1.2...v0.2.0) (2026-10-28)


### ⚠ BREAKING CHANGES

* **tui,vt:** Compositor::draw_shortcut_hud takes a ShortcutLayout, the shortcuts and the prefix; hud_rect is replaced by shortcut_layout. CellStyle gains a `reverse` field.
* **tui,vt,node:** Grid::cells is removed (use Grid::screen_lines); Compositor::draw_pane_content and Compositor::draw_dividers take a &mut Canvas.
* library API: daemon::run_daemon takes state_dir and config,
* protocol Output events gain offset/next, Subscribe gains since, and new Lagged/Agent events; DaemonState::new takes a state directory.
* `mpx ls` lists sessions (use `mpx list-panes`); Ctrl-a is no longer a leader key; `swap-pane` takes `--source`; the JSON protocol changed.

### Features

* actor daemon, idempotent requests, durable pipes, session restore ([267c3bb](https://github.com/casonadams/mpx/commit/267c3bb9bb2c5d94e1c0ca91024aa5d17e165191))
* agent manager, tmux parity, and agent-to-agent primitives ([8a9cf73](https://github.com/casonadams/mpx/commit/8a9cf73f41ecb7e0b4faa1325ea3cb5627fbbdd3))
* **agents:** add rho as built-in agent harness with recovery support ([e840f38](https://github.com/casonadams/mpx/commit/e840f38b73b6ae5978d1217807fb8b15786fb520))
* **config:** add [style] theming, borders, status line, and dimming options ([492998b](https://github.com/casonadams/mpx/commit/492998b70bbc3eeb6b79987b4a65f1ecf1a93e6b))
* **tui,vt:** complete delayed shortcut popup, click-to-focus, editor bar fidelity ([f041d34](https://github.com/casonadams/mpx/commit/f041d34e8e8c04bc8e72af027d0a92b338f996f5))
* **tui:** add copy mode search up (?) and search down (/) ([69a126d](https://github.com/casonadams/mpx/commit/69a126ddc7b9a0640fd5b9eb06036e0b6c105ffc))
* **tui:** enable switching windows and focusing panes by clicking status bar tabs ([cdc601c](https://github.com/casonadams/mpx/commit/cdc601c391d74a6ef3e4e3c2a7ccbf88f4fb74e8))
* **tui:** map prefix s to agents, show zoom and copy indicators in status bar, and add tab completion cycling ([06e78b4](https://github.com/casonadams/mpx/commit/06e78b45e606c0ebbdde158fb18ac6272f53aa75))
* **tui:** restore vertical shortcut popup and clean up web pages ([f22fc2e](https://github.com/casonadams/mpx/commit/f22fc2ed6812f130e743245b1b2cbeb154369d41))


### Bug Fixes

* **build:** resolve windows compilation failure in pty and sessions ([e1e341f](https://github.com/casonadams/mpx/commit/e1e341f9ebc61607b68c9be566c0655b9d7b7bd9))
* **cli,tests:** detach daemon process on Windows and gate Unix-specific e2e tests ([aabdcc7](https://github.com/casonadams/mpx/commit/aabdcc709eabc56444ebaf850adba50614b3bbac))
* **cli:** refuse and stop daemons from incompatible mpx versions ([429bf73](https://github.com/casonadams/mpx/commit/429bf733b2dc100603c244885280676d24e1420a))
* **daemon:** keep window names given at creation ([f56f28f](https://github.com/casonadams/mpx/commit/f56f28fcc2ac9e781388e0a17919239692c3ac30))
* **ipc,tests,ci:** normalize Windows pipe endpoints and add Unix tools to runner PATH ([0652bd4](https://github.com/casonadams/mpx/commit/0652bd4ca5ce0cf7777b3398660233ea8c942e35))
* **node,cli:** treat killed task as None exit code and match terminal viewport in layout test ([a09c59a](https://github.com/casonadams/mpx/commit/a09c59acf3b696008be05bbba9a8065e5c00a77c))
* **tests:** gate raw pty input tests to Unix in tui app suite ([b91bb9b](https://github.com/casonadams/mpx/commit/b91bb9bc2a0cbdc8be999243779f207546d3dd54))
* **tests:** handle unsupported process probe on Windows in node tests ([e72b1ed](https://github.com/casonadams/mpx/commit/e72b1edd88d63aac5f07c75c13a4ac0f0dcd6591))
* **tests:** resolve Windows test compilation and symlink errors ([bb9b731](https://github.com/casonadams/mpx/commit/bb9b7313098a5114d295f4d1cfb1e7cf8a5cc6a8))
* **tests:** silence unused logs helper warning on Windows ([a5d02a8](https://github.com/casonadams/mpx/commit/a5d02a870888b15ac2f81d30db522fd616ec9c90))
* **tests:** use sh instead of /bin/sh in pty basics test for Windows ([8343181](https://github.com/casonadams/mpx/commit/834318117841687abb131d64f91b4ea0c6f9bda7))
* **tui:** align clock to edge, remove prefix badge, silence apple terminal session restore ([7bf3b98](https://github.com/casonadams/mpx/commit/7bf3b98cd34002afabf8f779f989106e79e2fb88))


### Performance Improvements

* **tui,vt,node:** incremental frames, row-rotation scrolling, syscall cwd ([745dc7b](https://github.com/casonadams/mpx/commit/745dc7b285122afb83d00be5c7f6a58c1af5aeba))
* **vt,buffer,ipc,tui:** optimize scrollback tailing, ring buffer reads, probe concurrency, and copy search ([d6c43be](https://github.com/casonadams/mpx/commit/d6c43be02fec19f1732332eedb50ca6961828506))


### Tests

* cover every function in the change blast radius ([93fb026](https://github.com/casonadams/mpx/commit/93fb02624a3d7cb465a1814deed667a18f37c975))

## [0.1.2](https://github.com/casonadams/mpx/compare/v0.1.1...v0.1.2) (2026-10-26)


### Features

* **mcp,layout:** support detached pane split, explicit focus, and non-blocking status tools ([6582055](https://github.com/casonadams/mpx/commit/65820551fd89a2f4c0275f1aff0bfcda74a4692d))
* **tui,pty:** inherit pane cwd on split/new-window, format 12h time with seconds, and eliminate copy mode badge flicker ([58aae49](https://github.com/casonadams/mpx/commit/58aae49bcaff908d685ab74621c257ae808e1bd0))
* **tui:** add 1-second status bar clock update and subtle tasteful pane dimming ([9f62549](https://github.com/casonadams/mpx/commit/9f625493fdcca9dbac09a2a635141c521376cd10))
* **tui:** add green active pane outline, box-drawing junction connectors, and subtle bg dimming ([3cbe4f7](https://github.com/casonadams/mpx/commit/3cbe4f7d3d0b84f47bb231a51f4ef2d33707a816))


### Bug Fixes

* **tests:** use Windows Named Pipe path format for test daemon listener ([290e1d6](https://github.com/casonadams/mpx/commit/290e1d6f1d2c683d00091a0d737e90e5271b7f54))
* **tui,ci:** ensure clean terminal exit and fix Windows Named Pipe connection retry ([c68b7c7](https://github.com/casonadams/mpx/commit/c68b7c791c02093d8ea5d7d79406beb67b150e09))
* **tui:** disable autowrap to eliminate bottom row scrolling trails and join task stdout ([c524e8e](https://github.com/casonadams/mpx/commit/c524e8e4f73c3f8a8907f920ce55c8ad53206721))
* **tui:** eliminate cursor flickering with DEC 2026 sync updates and frame pacing ([f1ab3ae](https://github.com/casonadams/mpx/commit/f1ab3ae73747be89e7f668905126a9c68462f628))
* **tui:** eliminate mouse drag latency, restore clean HUD popup dismissal, and fix Windows CI ([6eda165](https://github.com/casonadams/mpx/commit/6eda16542bb98402cd8d5a4bda74e088726b6443))
* **tui:** eliminate mouse move redraws to stop cursor flicker, enable mouse drag selection, and fix scrollback navigation ([1bc51a8](https://github.com/casonadams/mpx/commit/1bc51a845f05aae7eae43b44c603a3a95ecade4a))
* **tui:** ensure clean exit when last pane exits or user detaches/quits ([5564a6d](https://github.com/casonadams/mpx/commit/5564a6d9037362e485e85b562c3bacc3c97db062))
* **tui:** preserve native terminal background untouched and dim only text ([4dbe13c](https://github.com/casonadams/mpx/commit/4dbe13c2b62fb6d641a2d6a0cce9740d0ae5e382))
* **vt:** implement DECSTBM margins, SU, SD, DL, IL, and RI for perfect Neovim scrolling ([352cbdc](https://github.com/casonadams/mpx/commit/352cbdc5a8803141308e144fe8576fa339d42735))


### Performance Improvements

* **tui,vt:** optimize grid scrolling, layout caching, diff rendering, and tail scan ([917fbe0](https://github.com/casonadams/mpx/commit/917fbe05065205e79f54ae59e5385af8eee784a8))

## [0.1.1](https://github.com/casonadams/mpx/compare/v0.1.0...v0.1.1) (2026-10-26)


### Features

* **cli:** make bare mpx start or attach to interactive session by default ([c110936](https://github.com/casonadams/mpx/commit/c110936511f542a55820dc82a934e21263b12dbc))
* **core:** implement mpx stream supervisor and cross-platform IPC foundation ([ab2ebd7](https://github.com/casonadams/mpx/commit/ab2ebd75ed8fa072d0e7bbd28b47538109a5cbfa))
* **pipe,mcp:** implement inter-agent virtual pipes and stdio MCP server ([ba7194a](https://github.com/casonadams/mpx/commit/ba7194afb3b4d21ef91f2788bda1972014c39aa8))
* **tui,daemon:** auto-destroy and collapse panes on process exit ([6de1502](https://github.com/casonadams/mpx/commit/6de1502ed3b89f4f0b835cc23cdaa50317a8f3bf))
* **tui,layout:** reserve 1-char divider lines between panes and purge dead nodes ([a1d1c34](https://github.com/casonadams/mpx/commit/a1d1c34b9e2d72f84820a7ed21c4f96d73c28c77))
* **tui,vt:** implement 100k line scrollback buffer in copy mode and Neovim vertical popup ([19a2122](https://github.com/casonadams/mpx/commit/19a2122cfd14d84fd598b544ce18dd9873d9819c))
* **tui:** clean minimalist tmux-style layout, live cursor, and which-key popup ([c3c83d9](https://github.com/casonadams/mpx/commit/c3c83d9bf0718083ae41526579b8fedf0ad60978))
* **tui:** full tmux parity with window tabs (c/n/p/0-9), mouse mode, vi copy mode, and modern right-side HUD ([24f629a](https://github.com/casonadams/mpx/commit/24f629a2e21c8dcdb855e75cc9ba312244ab0d48))
* **tui:** implement full vi copy/visual mode with shift-v row highlight, movable cursor, and Neovim floating HUD ([004b62e](https://github.com/casonadams/mpx/commit/004b62e0bbd876b0c61923c3509f32eedb5ff6de))
* **tui:** implement full-screen interactive compositor and mpx attach ([8ff1a38](https://github.com/casonadams/mpx/commit/8ff1a384e9cdca53929d7048d2f7c9eab28a9703))
* **vt,layout:** implement virtual terminal grid and binary split tree layout ([7b7d078](https://github.com/casonadams/mpx/commit/7b7d078baa184ab9be7cc0b5cc2b8d9043703cb4))


### Bug Fixes

* **pty,tui:** prevent byte drops on concurrent reads, ensure active shell spawning, and fix terminal keycodes ([695490b](https://github.com/casonadams/mpx/commit/695490bd414145cadb18255a67ed745ee766754d))
* **tui,vt:** support 24-bit TrueColor, fix color degradation in convert_color, and reset cell backgrounds ([124c2df](https://github.com/casonadams/mpx/commit/124c2dff7549fee746c28c3da70bb8f5b405e4ce))
* **tui:** align popup box borders and remove which-key title ([24b83bc](https://github.com/casonadams/mpx/commit/24b83bc0cdf9d0e8c3bd7d4503f0b3336d08311a))
* **tui:** auto-spawn window on startup, ensure daemon health ping, and add stop/kill-server command ([14d464c](https://github.com/casonadams/mpx/commit/14d464c927f8fd4d5bc2e6590a80b3b7e8a21054))
* **tui:** correct split directions for % and " and allow unlimited consecutive splits ([750b0b3](https://github.com/casonadams/mpx/commit/750b0b3645495a40f2c0638a307e420d3739110a))
* **tui:** eliminate cursor jumping with atomic frame buffer and add live PTY stream reflow on resize ([96b9cf3](https://github.com/casonadams/mpx/commit/96b9cf3caadc53f7365405147c92342934b808ad))
* **vt,pty:** respond immediately to DSR cursor reports and DA queries so Neovim exits without delay ([a9832c1](https://github.com/casonadams/mpx/commit/a9832c143ee14f4de8b74e70c4156e99f9bb93f6))


### Performance Improvements

* **tui:** add Event::Paste, key batching, and chunk draining for instantaneous pasting ([d4e0ab8](https://github.com/casonadams/mpx/commit/d4e0ab883db166147d5c4f086bf6977ee9bdb039))
