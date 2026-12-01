pipeline {
    agent any

    options {
        timestamps()
        timeout(time: 30, unit: 'MINUTES')
        // Per branch/PR job: a newer commit supersedes the one still running for the same job.
        disableConcurrentBuilds(abortPrevious: true)
        buildDiscarder(logRotator(numToKeepStr: '20', artifactNumToKeepStr: '5'))
    }

    stages {
        stage('Checkout') {
            steps {
                script {
                    def sha = sh(script: 'git rev-parse HEAD', returnStdout: true).trim()
                    currentBuild.description = "${env.BRANCH_NAME} @ ${sha.take(12)}"
                    echo "branch=${env.BRANCH_NAME} change=${env.CHANGE_ID ?: 'none'} target=${env.CHANGE_TARGET ?: 'none'} commit=${sha}"
                }
            }
        }

        stage('Environment') {
            steps {
                sh '''
                set -eu
                echo "kernel: $(uname -srm)"
                echo "cpus: $(nproc)"
                free -h || true
                rustc --version
                cargo --version
                rustfmt --version
                cargo clippy --version || true
                git --version
                pkg-config --modversion alsa x11 wayland-client xkbcommon gl egl
                '''
            }
        }

        stage('Format') {
            steps {
                sh 'cargo fmt --all -- --check'
            }
        }

        stage('Clippy') {
            steps {
                sh 'cargo clippy --workspace --all-targets --all-features -- -D warnings'
            }
        }

        stage('Tests') {
            steps {
                sh 'cargo test --workspace --all-features'
            }
        }

        stage('Policy') {
            steps {
                sh '''
                set -eu

                if git ls-files --error-unmatch .env >/dev/null 2>&1; then
                    echo "ERROR: .env is tracked by git"
                    exit 1
                fi
                if git ls-files | grep -E '(^|/)\\.env($|\\.)' | grep -v '\\.env\\.example$' | grep -q .; then
                    echo "ERROR: an environment file other than .env.example is tracked"
                    exit 1
                fi
                if [ -d .github/workflows ] && [ -n "$(ls -A .github/workflows)" ]; then
                    echo "ERROR: GitHub Actions workflows are not permitted; Jenkins is the CI authority"
                    exit 1
                fi

                deps="$(cargo tree -p famcore-core --prefix none --no-dedupe)"
                for forbidden in winit wgpu eframe egui cpal alsa rodio sdl2 famcore-persistence; do
                    if printf '%s\n' "$deps" | grep -Eq "^${forbidden} v"; then
                        echo "ERROR: famcore-core must stay free of host presentation/audio crates: ${forbidden}"
                        exit 1
                    fi
                done

                audio_deps="$(cargo tree -p famcore-audio --prefix none --no-dedupe)"
                for forbidden in famcore-core tetanes-core egui eframe winit; do
                    if printf '%s\n' "$audio_deps" | grep -Eq "^${forbidden} v"; then
                        echo "ERROR: famcore-audio must stay independent of the engine and UI: ${forbidden}"
                        exit 1
                    fi
                done

                app_direct="$(cargo tree -p famcore-app --depth 1 --prefix none)"
                if printf '%s\n' "$app_direct" | grep -Eq '^tetanes-core v'; then
                    echo "ERROR: famcore-app must reach the engine only through famcore-core"
                    exit 1
                fi

                persistence_deps="$(cargo tree -p famcore-persistence --prefix none --no-dedupe)"
                for forbidden in famcore-core tetanes-core egui eframe cpal winit; do
                    if printf '%s\n' "$persistence_deps" | grep -Eq "^${forbidden} v"; then
                        echo "ERROR: famcore-persistence must stay independent of the engine/UI/audio: ${forbidden}"
                        exit 1
                    fi
                done

                echo "policy checks passed"
                '''
            }
        }

        stage('Release build') {
            steps {
                sh 'cargo build --workspace --release'
            }
        }

        stage('Binary smoke') {
            steps {
                // Runs before any window is opened, so it needs no display but does prove the
                // release binary links and parses its command line.
                sh './target/release/famcore --help > /dev/null'
            }
        }

        stage('Package') {
            steps {
                sh '''
                set -eu
                mkdir -p target/ci

                sha="$(git rev-parse HEAD)"
                {
                    echo "project=FamCore"
                    echo "commit=${sha}"
                    echo "branch=${BRANCH_NAME:-unknown}"
                    echo "built_at=$(date -u +%Y-%m-%dT%H:%M:%SZ)"
                    rustc --version
                    cargo --version
                } > target/ci/build-manifest.txt

                cp target/release/famcore target/ci/famcore
                sha256sum Cargo.lock target/ci/famcore > target/ci/sha256sums.txt
                find target/release -maxdepth 1 -name 'libfamcore_core*.rlib' -exec sha256sum {} + >> target/ci/sha256sums.txt

                # Facts only: this report does not choose a licence for FamCore.
                ./scripts/dependency_inventory.py > target/ci/dependency-inventory.md
                '''
            }
        }
    }

    post {
        always {
            archiveArtifacts(
                artifacts: 'target/ci/**',
                allowEmptyArchive: true,
                fingerprint: true
            )
        }
    }
}
