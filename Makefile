# GNU Make 3.81 (macOS) and Linux. ./dev removes its temporary builds.
PREFIX ?= $(HOME)/.local
DESTDIR ?=
export PREFIX DESTDIR

.PHONY: help install uninstall doctor check test check-update upgrade
help:
	@printf '%s\n' \
	  'make doctor     Check the toolchain and clipboard options' \
	  'make install    Build and install remacs in PREFIX/bin (default ~/.local/bin)' \
	  'make check-update  Check the latest stable release on GitHub' \
	  'make upgrade    Upgrade the installed executable without compiling' \
	  'make uninstall  Remove only the installed executable' \
	  'make test       Run unit tests' \
	  'make check      Run formatting, Clippy and tests' \
	  'Use PREFIX=/usr/local or DESTDIR=/tmp/stage for packaging.'

doctor:
	@set -eu; \
	for tool in cargo rustc cc c++ install mktemp; do \
	  command -v "$$tool" || { echo "Missing $$tool. See README.md for prerequisites." >&2; exit 1; }; \
	done; \
	rustc --version; \
	case "$$(uname -s)" in \
	  Darwin) echo 'macOS clipboard (native, pbcopy fallback)' ;; \
	  Linux) if [ -n "$${WAYLAND_DISPLAY:-}" ]; then helper=wl-copy; \
	         elif [ -n "$${DISPLAY:-}" ]; then helper=xclip; \
	         else echo 'No desktop display detected. For SSH see REMACS_CLIPBOARD=osc52 in README.md.'; exit 0; fi; \
	         command -v "$$helper" || echo "Native clipboard. Optional $$helper keeps copies after exit." ;; \
	esac

install: doctor
	@set -eu; \
	test -n "$$PREFIX"; \
	stage=$$(mktemp -d "$${TMPDIR:-/tmp}/remacs-install.XXXXXXXX"); \
	trap 'rm -rf -- "$$stage"' EXIT; \
	trap 'exit 1' HUP INT TERM; \
	PATH="$$PATH:$$stage/bin" ./dev install --locked --path . --no-track --root "$$stage"; \
	dir="$$DESTDIR$$PREFIX/bin"; \
	mkdir -p "$$dir"; \
	install -m 755 "$$stage/bin/remacs" "$$dir/remacs"; \
	echo "Installed $$dir/remacs"; \
	if [ -z "$$DESTDIR" ]; then \
	  case ":$$PATH:" in *":$$dir:"*) ;; *) echo "Add $$dir to PATH to run remacs." ;; esac; \
	fi

uninstall:
	@set -eu; test -n "$$PREFIX"; rm -f -- "$$DESTDIR$$PREFIX/bin/remacs"

test:
	./dev test --locked --all-targets

check:
	./dev

check-update upgrade:
	@set -eu; \
	bin="$$DESTDIR$$PREFIX/bin/remacs"; \
	test -x "$$bin" || { echo "Run make install first." >&2; exit 1; }; \
	"$$bin" --$@
