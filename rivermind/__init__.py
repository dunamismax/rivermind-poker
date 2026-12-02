"""RiverMind Poker's Python reference no-limit hold'em engine, frozen (D-32).

The site, its tables and its API are TypeScript in ``web/`` (D-14). The bots'
card tables, training, evaluation and serving bundles are Rust, in ``crates/``
(P9.3c), as is the engine's differential reference. What is left here is the
Python engine and its rule hands (``test/engine/fixtures.py``, exported to
``rules.json``), until P9.3c ports them too.
"""
