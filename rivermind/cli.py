"""The ``rivermind-poker`` command: blueprints (card tables are Rust's ``tables`` since P9.3c)."""

from __future__ import annotations

import click

from rivermind.bots.cli import blueprint


@click.group()
@click.version_option(package_name="rivermind-poker")
def cli() -> None:
    """Train RiverMind Poker's bots and check the champions (the rest is Rust's, in crates/)."""


cli.add_command(blueprint, name="blueprint")
