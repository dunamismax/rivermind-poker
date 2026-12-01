"""Card abstraction tables for the trained bots (P5.2, ``docs/bots.md``).

Pre-flop hands fall into 169 lossless classes. On the flop, turn and river a
hand's bucket clusters its exact equity distribution; tables are stored once
per suit-isomorphism class of board. Rust's ``tables build`` writes a table
set with a manifest of its settings and SHA-256s (P9.3c), and ``CardTables``
opens one.
"""

from .tables import CardTables, TableError, verify_files

__all__ = ["CardTables", "TableError", "verify_files"]
