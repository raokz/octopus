test:
    cargo test --workspace

lint:
    cargo clippy --workspace --all-targets -- -D warnings
    cargo fmt --check

vm:
    vm/run.sh

# installs, breaks and boots whole systems (about five minutes)
vm-install:
    vm/install-all.sh

# installs typing in the real program; downloads 1.1 GB
vm-keyboard folder:
    vm/keyboard.sh {{folder}}
    vm/boot.py {{folder}} normal
