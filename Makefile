PREFIX ?= /usr/local
BINDIR ?= $(PREFIX)/bin
POLICYDIR ?= /usr/share/polkit-1/actions
SKILLDIR ?= $(HOME)/.claude/skills
CARGO ?= cargo

.PHONY: build test check install install-policy install-skill install-all uninstall uninstall-skill clean

build:
	$(CARGO) build --release

test:
	$(CARGO) test

check:
	$(CARGO) fmt --check
	$(CARGO) clippy --all-targets -- -D warnings

install: build
	install -Dm755 target/release/approve $(DESTDIR)$(BINDIR)/approve

install-policy:
	install -Dm644 data/org.agentaprover.approve.policy $(DESTDIR)$(POLICYDIR)/org.agentaprover.approve.policy

# Installs the agent skill for Claude Code (override SKILLDIR for other agents).
install-skill:
	install -Dm644 .claude/skills/approve/SKILL.md $(SKILLDIR)/approve/SKILL.md

install-all: install install-policy install-skill

uninstall:
	rm -f $(DESTDIR)$(BINDIR)/approve
	rm -f $(DESTDIR)$(POLICYDIR)/org.agentaprover.approve.policy

uninstall-skill:
	rm -rf $(SKILLDIR)/approve

clean:
	$(CARGO) clean
