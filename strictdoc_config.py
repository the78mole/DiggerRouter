from strictdoc.core.project_config import ProjectConfig


def create_config() -> ProjectConfig:
    return ProjectConfig(
        project_title="DiggerRouter",
        dir_for_sdoc_cache="output/_cache",
        project_features=[
            "TABLE_SCREEN",
            "TRACEABILITY_SCREEN",
            "DEEP_TRACEABILITY_SCREEN",
            "TRACEABILITY_MATRIX_SCREEN",
            "SEARCH",
            "PROJECT_STATISTICS_SCREEN",
            "CHOICE_STATISTICS_SCREEN",
            "TREE_MAP_SCREEN",
            "DIFF",
            # Links requirements with the source code. The code refers to the
            # requirements with @relation(UID, scope=...), see CONTRIBUTING.md.
            "REQUIREMENT_TO_SOURCE_TRACEABILITY",
            # Reads Python and Rust with Tree-sitter so that relations can
            # point to functions instead of only to files.
            "SOURCE_FILE_LANGUAGE_PARSERS",
            # ALL_FEATURES does not switch on STATIC_EDITING.
            "STATIC_EDITING",
        ],
        grammars={
            "@diggerrouter": "req/sdoc/grammar.sgra",
        },
        include_doc_paths=[
            "/req/sdoc/",
        ],
        # StrictDoc searches only these files for @relation markers.
        include_source_paths=[
            "/board/src/**.rs",
            "/board/tests/**.rs",
            "/core/src/**.rs",
            "/core/tests/**.rs",
            "/plugin/**.py",
            "/tests/**.py",
            "/tools/**.py",
        ],
    )
