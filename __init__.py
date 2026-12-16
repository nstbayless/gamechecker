"""Identify game ROMs and disc images.

    import romid
    game = romid.identify("Silpheed (USA).chd")
    game.certainty, game.id, game.system.id, game.name, game.region
"""
from .database import Database, DatabaseMissing
from .identify import FOUND, NOT_FOUND, UNSURE, Game, System, identify

__all__ = ["identify", "Game", "System", "Database", "DatabaseMissing", "FOUND", "UNSURE", "NOT_FOUND"]
