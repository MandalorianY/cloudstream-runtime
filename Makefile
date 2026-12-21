PYTHON ?= python3.14

.PHONY: check architecture-check architecture-report test verify verify-ios build-ios

check:
	@$(PYTHON) -m unittest discover -s Tests -p 'test_boundaries.py'
	@$(PYTHON) scripts/check-boundaries.py
	@$(MAKE) architecture-check

architecture-check:
	cargo test --locked -p cloudstream-runtime --test architecture

ARCH_BASELINE ?= Tests/Architecture/complexity.json
architecture-report:
	cargo run --locked -p cloudstream-runtime --example architecture_report -- "$(ARCH_BASELINE)"

.PHONY: sdk-build sdk-verify
sdk-build:
	@$(PYTHON) scripts/sdk_inventory.py --build

sdk-verify:
	@$(PYTHON) scripts/sdk_inventory.py --check

.PHONY: fixtures-build fixtures-verify
fixtures-build:
	@$(PYTHON) scripts/fixture_inventory.py --build

fixtures-verify:
	@$(PYTHON) scripts/fixture_inventory.py --check

test: sdk-verify fixtures-verify check
	$(PYTHON) -m unittest discover -s Tests -p 'test_*.py'
	cargo test --locked --workspace --lib
	cargo test --locked -p cloudstream-runtime --bin runtime-probe

verify verify-ios: sdk-verify
	$(MAKE) fixtures-build
	$(MAKE) check repository-check
	$(PYTHON) scripts/verify-standalone.py $(if $(filter verify-ios,$@),--ios)

build-ios:
	bash scripts/build-library.sh

.PHONY: check-android conformance platform-report
check-android:
	@bash scripts/check-android.sh

platform-report: sdk-verify fixtures-verify
	$(PYTHON) -m unittest discover -s Tests -p 'test_capabilities.py'
	$(PYTHON) -m unittest discover -s Tests -p 'test_apple_exports.py'
	$(PYTHON) -m unittest discover -s Tests -p 'test_platform_report.py'
	$(PYTHON) Tests/Conformance/Runner/run.py $(if $(filter 1,$(REQUIRE_EVIDENCE)),--require-evidence) \
		$(if $(EVIDENCE),--evidence "$(EVIDENCE)") $(if $(SCAN),--scan "$(SCAN)") $(if $(BASELINE),--baseline "$(BASELINE)") \
		$(if $(PLATFORM),--platform "$(PLATFORM)") $(if $(HOST_PROBE),--host $(HOST_PROBE))

conformance: platform-report
	$(PYTHON) scripts/test-c-host.py

.PHONY: repository-check distribution-check security-check
repository-check:
	$(PYTHON) scripts/check-repository.py

distribution-check:
	$(PYTHON) scripts/check-repository.py --distribution
	@changes=$$(git status --porcelain) && test -z "$$changes" || { echo "Use a clean standalone checkout."; exit 1; }

security-check:
	actionlint .github/workflows/*.yml
	gitleaks git --redact --log-opts=--all
	gitleaks dir --redact --max-archive-depth=2 Sources
	cargo audit

.PHONY: sdk-check readiness
sdk-check: sdk-verify
	$(PYTHON) scripts/build-sdk-libraries.py --check

readiness: security-check verify conformance
	$(MAKE) distribution-check

.PHONY: scan diagnose regression-check
scan diagnose regression-check: export REPO := $(value REPO)
scan diagnose regression-check: export PACKAGE := $(value PACKAGE)
scan diagnose regression-check: export OUT := $(value OUT)
scan diagnose regression-check: export BASELINE := $(value BASELINE)
scan diagnose regression-check: export CASES := $(value CASES)
scan diagnose regression-check: export JOBS := $(value JOBS)
scan diagnose regression-check:
	$(PYTHON) Tools/Compatibility/extension_audit.py $@
