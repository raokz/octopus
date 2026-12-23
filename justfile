test:
    cargo test --workspace

lint:
    cargo clippy --workspace --all-targets -- -D warnings
    cargo fmt --check

# the command that opens it, against a pretend GitHub
launcher:
    shellcheck install.sh release/*.sh vm/*.sh
    release/test_install.py

# what gets published, in dist/
dist:
    release/build.sh

vm:
    vm/run.sh

# installs, breaks and boots whole systems (about five minutes)
vm-install:
    vm/install-all.sh

# installs typing in the real program; downloads 1.1 GB
vm-keyboard folder:
    vm/keyboard.sh {{folder}}
    vm/boot.py {{folder}} normal
