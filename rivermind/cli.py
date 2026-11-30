"""The ``rivermind-poker`` command: card tables and blueprints."""

from __future__ import annotations

import click

from rivermind.bots.cli import blueprint, tables


@click.group()
@click.version_option(package_name="rivermind-poker")
def cli() -> None:
    """Build card tables and train, evaluate and export RiverMind Poker's bots."""


cli.add_command(tables, name="tables")
cli.add_command(blueprint, name="blueprint")
