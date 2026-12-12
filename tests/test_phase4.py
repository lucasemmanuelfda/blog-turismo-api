"""Testes da Fase 4 e aplicação idempotente do piloto verified_programs / structured_meta."""
from __future__ import annotations

import json

from sqlalchemy import create_engine, select
from sqlalchemy.orm import sessionmaker

from app import models
from app.database import Base
from app.services.pilot import PILOT_POSTS, apply_pilot


def _setup_sqlite_session():
    engine = create_engine("sqlite:///:memory:", connect_args={"check_same_thread": False})
    Base.metadata.create_all(bind=engine)
    return sessionmaker(bind=engine, autoflush=False, autocommit=False)


def test_apply_pilot_backup_values_and_idempotency(tmp_path):
    Session = _setup_sqlite_session()
    with Session() as db:
        for idx, slug in enumerate(PILOT_POSTS.keys(), 1):
            db.add(
                models.Post(
                    title=f"Post {idx}",
                    slug=slug,
                    content="Conteúdo publicado de referência.",
                    status="published",
                )
            )
        db.commit()

        backup_file = tmp_path / "pilot-backup.json"
        res1 = apply_pilot(db, backup_path=backup_file, dry_run=False)

        assert res1["updated"] == 4
        assert res1["missing"] == []
        assert backup_file.exists()
        backup_data = json.loads(backup_file.read_text(encoding="utf-8"))
        assert len(backup_data) == 4
        assert {row["slug"] for row in backup_data} == set(PILOT_POSTS.keys())
        # Backup deve capturar o estado ANTERIOR à escrita
        assert all(row["travel_meta"] in ("{}", None) for row in backup_data)

        posts = {
            p.slug: p
            for p in db.scalars(select(models.Post).where(models.Post.slug.in_(list(PILOT_POSTS.keys())))).all()
        }

        maragogi_tm = json.loads(posts["maragogi-a-sao-miguel-dos-milagres-roteiro-de-7-dias"].travel_meta)
        maragogi_sm = json.loads(posts["maragogi-a-sao-miguel-dos-milagres-roteiro-de-7-dias"].structured_meta)
        assert maragogi_tm["verified_programs"] == ["aviasales"]
        assert maragogi_sm["needs_car"] is True
        assert maragogi_sm["budget_estimate"] == ""
        assert maragogi_sm["author_name"] == ""

        lencois_tm = json.loads(
            posts["lencois-maranhenses-como-escolher-entre-barreirinhas-atins-e-santo-amaro"].travel_meta
        )
        assert lencois_tm["verified_programs"] == ["aviasales"]

        esim_tm = json.loads(posts["como-usar-esim-em-viagens-internacionais-guia-pratico"].travel_meta)
        assert esim_tm["verified_programs"] == ["airalo", "yesim"]
        assert esim_tm["is_international"] is True

        chi_tm = json.loads(posts["guia-chicago-citypass-vale-a-pena-e-como-economizar"].travel_meta)
        chi_sm = json.loads(posts["guia-chicago-citypass-vale-a-pena-e-como-economizar"].structured_meta)
        assert chi_tm["verified_programs"] == ["klook", "airalo", "aviasales"]
        assert "compensair" not in chi_tm["verified_programs"]
        assert chi_tm["iata_code"] == "ORD"
        assert chi_sm["needs_car"] is False
        assert chi_sm["duration"] == "4 dias"
        assert chi_sm["budget_estimate"] == ""

        # Segunda execução deve ser 100% idempotente sem reescrever
        backup_file_2 = tmp_path / "pilot-backup-2.json"
        res2 = apply_pilot(db, backup_path=backup_file_2, dry_run=False)
        assert res2["updated"] == 0
        assert len(res2["unchanged"]) == 4
        assert not backup_file_2.exists()
