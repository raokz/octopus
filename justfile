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

# the command in the official ISO, also from Ventoy (three machines at a time,
# with 24 GB of memory in all); see vm/iso.py and vm/ventoy.sh
vm-iso folder: dist
    printf '%s\n' install ventoy ventoy_grub2 small konsole | xargs -P 3 -I{} vm/iso.py {{folder}}/{} {}
