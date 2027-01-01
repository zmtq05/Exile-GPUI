import re


# TLC 2.19 ModelConfig.ALL_KEYWORDS delimit sections independently of line breaks.
_KEYWORDS = {
    "CONSTANT", "CONSTANTS", "CONSTRAINT", "CONSTRAINTS", "ACTION_CONSTRAINT",
    "ACTION_CONSTRAINTS", "INVARIANT", "INVARIANTS", "INIT", "NEXT", "VIEW",
    "SYMMETRY", "SPECIFICATION", "PROPERTY", "PROPERTIES", "TYPE", "TYPE_CONSTRAINT",
    "CHECK_DEADLOCK",
}
_TOKEN = re.compile(r'\\\*[^\r\n]*|"(?:\\.|[^"\\])*"|\(\*|\w+', re.ASCII)
_COMMENT_DELIMITER = re.compile(r"\(\*|\*\)")


def active_rules(config):
    section = None
    offset = depth = 0
    while match := (_COMMENT_DELIMITER if depth else _TOKEN).search(config, offset):
        offset = match.end()
        token = match[0]
        if token == "(*":
            depth += 1
        elif token == "*)":
            depth -= 1
        elif token.startswith(('"', "\\*")):
            continue
        elif token in _KEYWORDS:
            section = token
        elif section in {"INVARIANT", "INVARIANTS"}:
            yield "INVARIANT", token
        elif section in {"PROPERTY", "PROPERTIES"}:
            yield "PROPERTY", token


def missing_trace_properties(config):
    required = {"ModelStepAllowed", "ObservationIsChecked", "ReplayCompletes"}
    return required - {name for kind, name in active_rules(config) if kind == "PROPERTY"}
