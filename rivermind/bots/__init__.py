"""RiverMind's offline Python, frozen and being ported to Rust (D-32, P9.3c).

The bots that play through ``SeatView`` (the simple bots, the blueprint
policies and Medium) and the serving-bundle reader are the Rust core's since
P9.3c (``crates/rivermind-core``). What is left here is the card tables'
reader (``cards``) and the trainer (``blueprint``), until Rust replaces them.
"""
