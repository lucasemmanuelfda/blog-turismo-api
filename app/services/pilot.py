"""Aplicação idempotente e segura do piloto verified_programs e structured_meta."""
from __future__ import annotations

import json
import subprocess
import tempfile
from pathlib import Path
from typing import Any

from sqlalchemy import select
from sqlalchemy.orm import Session

from app import models
from app.services.validator import missing_structured_fields
from app.timeutil import utcnow

# Evidência de cobertura verificada em 2026-12-12:
# - guia-chicago-citypass-vale-a-pena-e-como-economizar: Chicago CityPASS vendido no Klook;
#   aeroportos ORD e MDW liberados em VALID_IATA_CODES; Compensair explicitamente fora.
PILOT_EVIDENCE: dict[str, str] = {
    "guia-chicago-citypass-vale-a-pena-e-como-economizar": (
        "Chicago CityPASS vendido no Klook, verificado em 2026-12-12; "
        "ORD e MDW adicionados a VALID_IATA_CODES; Compensair fora deste post."
    ),
}

PILOT_POSTS: dict[str, dict[str, Any]] = {
    "maragogi-a-sao-miguel-dos-milagres-roteiro-de-7-dias": {
        "travel_meta": {
            "is_international": False,
            "iata_code": "MCZ",
            "verified_programs": ["aviasales"],
            "verified_at": "2026-12-12",
            "offer_links": {},
        },
        "structured_meta": {
            "destination": "Maragogi e São Miguel dos Milagres",
            "state": "Alagoas",
            "coordinates": "",
            "best_season": "Outubro a março (dias ensolarados e mar claro; maio a julho chove mais)",
            "duration": "7 dias",
            "budget_estimate": "",
            "budget_collected_at": "",
            "bases": ["Maragogi", "São Miguel dos Milagres", "Porto de Pedras"],
            "needs_car": True,
            "where_to_stay": [
                "Maragogi (centro)",
                "Porto da Rua",
                "Praia de Japaratinga",
                "São Miguel dos Milagres",
                "Praia do Patacho",
                "Praia do Toque",
            ],
            "where_to_eat": [
                "Bolinho de Goma de Maragogi",
                "Chiclete de Camarão",
                "Sururu ao Leite de Coco",
            ],
            "tours": [
                "Piscinas Naturais de Taocas e Barra Grande",
                "Caminho de Moisés",
                "Observação de Peixe-Boi no Rio Tatuamunha",
                "Piscinas Naturais da Praia do Patacho",
                "Passeio de jangada na Praia do Toque",
            ],
            "transport": (
                "Aeroporto de Maceió (MCZ) ou Recife (REC), rodovia AL-101 "
                "e balsa no Rio Manguaba entre Japaratinga e Porto de Pedras"
            ),
            "author_name": "",
            "author_bio": "",
            "reviewer_name": "",
            "official_sources": [],
        },
    },
    "lencois-maranhenses-como-escolher-entre-barreirinhas-atins-e-santo-amaro": {
        "travel_meta": {
            "is_international": False,
            "iata_code": "SLZ",
            "verified_programs": ["aviasales"],
            "verified_at": "2026-12-12",
            "offer_links": {},
        },
        "structured_meta": {
            "destination": "Lençóis Maranhenses",
            "state": "Maranhão",
            "coordinates": "",
            "best_season": "Junho a setembro (lagoas cheias e pouca chuva)",
            "duration": "5 a 7 dias (roteiro sugerido de 6 dias)",
            "budget_estimate": "",
            "budget_collected_at": "",
            "bases": ["Barreirinhas", "Atins", "Santo Amaro do Maranhão"],
            "needs_car": None,
            "where_to_stay": [
                "Barreirinhas (Centro e Bairro Tapuio)",
                "Santo Amaro (Sede)",
                "Atins (Miolo da Vila e Beira-Mar)",
            ],
            "where_to_eat": [
                "Restaurantes do Canto do Atins (camarão grelhado)",
                "Arroz de Cuxá em Barreirinhas",
            ],
            "tours": [
                "Circuito Lagoa Azul",
                "Circuito Lagoa Bonita",
                "Voadeira pelo Rio Preguiças até Atins (Vassouras e Mandacaru)",
                "Lagoas de Atins",
                "Lagoa da Gaivota e Betânia em Santo Amaro",
            ],
            "transport": (
                "Aeroporto de São Luís (SLZ), van até Barreirinhas (4h30) ou Santo Amaro (4h via BR-135/MA-402), "
                "lancha voadeira até Atins (1h30) e 4x4 credenciado no parque"
            ),
            "author_name": "",
            "author_bio": "",
            "reviewer_name": "",
            "official_sources": [],
        },
    },
    "como-usar-esim-em-viagens-internacionais-guia-pratico": {
        "travel_meta": {
            "is_international": True,
            "iata_code": "",
            "verified_programs": ["airalo", "yesim"],
            "verified_at": "2026-12-12",
            "offer_links": {},
        },
        "structured_meta": {
            "destination": "Viagens internacionais (exemplo prático em Lisboa)",
            "state": "",
            "coordinates": "",
            "best_season": "",
            "duration": "",
            "budget_estimate": "",
            "budget_collected_at": "",
            "bases": [],
            "needs_car": None,
            "where_to_stay": [],
            "where_to_eat": [],
            "tours": [],
            "transport": "Voos internacionais (exemplo: GRU/GIG para Aeroporto Humberto Delgado - LIS)",
            "author_name": "",
            "author_bio": "",
            "reviewer_name": "",
            "official_sources": [],
        },
    },
    "guia-chicago-citypass-vale-a-pena-e-como-economizar": {
        "travel_meta": {
            "is_international": True,
            "iata_code": "ORD",
            "verified_programs": ["klook", "airalo", "aviasales"],
            "verified_at": "2026-12-12",
            "offer_links": {},
        },
        "structured_meta": {
            "destination": "Chicago",
            "state": "Illinois (EUA)",
            "coordinates": "",
            "best_season": "",
            "duration": "4 dias",
            "budget_estimate": "",
            "budget_collected_at": "",
            "bases": ["The Loop", "River North", "Magnificent Mile"],
            "needs_car": False,
            "where_to_stay": [
                "River North / Wicker Park (ex.: Freehand Chicago)",
                "The Loop",
                "Magnificent Mile / Streeterville",
            ],
            "where_to_eat": ["Lou Malnati's", "Giordano's"],
            "tours": [
                "Shedd Aquarium",
                "Field Museum",
                "Art Institute of Chicago",
                "Shoreline Sightseeing Architecture River Tour",
                "Skydeck Chicago (Willis Tower)",
                "Museum of Science and Industry",
            ],
            "transport": "Aeroportos O'Hare (ORD) e Midway (MDW), metrô CTA (Blue Line e rede 'L') e trem METRA",
            "author_name": "",
            "author_bio": "",
            "reviewer_name": "",
            "official_sources": [],
        },
    },
}


def _canonical_json(raw: Any) -> str:
    if isinstance(raw, str):
        try:
            raw = json.loads(raw) if raw.strip() else {}
        except ValueError:
            raw = {}
    if not isinstance(raw, dict):
        raw = {}
    return json.dumps(raw, ensure_ascii=False, sort_keys=True)


def apply_pilot(
    db: Session,
    backup_path: str | Path | None = None,
    dry_run: bool = False,
) -> dict[str, Any]:
    """Aplica travel_meta e structured_meta do piloto de forma idempotente com backup prévio."""
    slugs = list(PILOT_POSTS.keys())
    posts = db.scalars(select(models.Post).where(models.Post.slug.in_(slugs))).all()
    by_slug = {p.slug: p for p in posts}

    backup_rows = [
        {
            "id": p.id,
            "slug": p.slug,
            "travel_meta": p.travel_meta,
            "structured_meta": p.structured_meta,
            "updated_at": p.updated_at.isoformat() if p.updated_at else None,
        }
        for p in posts
    ]

    pending_updates: list[tuple[models.Post, str, str]] = []
    unchanged: list[str] = []
    missing = [s for s in slugs if s not in by_slug]
    todos_by_slug: dict[str, list[str]] = {}

    for slug, payload in PILOT_POSTS.items():
        post = by_slug.get(slug)
        if not post:
            continue
        new_tm = _canonical_json(payload["travel_meta"])
        new_sm = _canonical_json(payload["structured_meta"])
        todos_by_slug[slug] = missing_structured_fields(payload["structured_meta"])
        if _canonical_json(post.travel_meta) == new_tm and _canonical_json(post.structured_meta) == new_sm:
            unchanged.append(slug)
        else:
            pending_updates.append((post, new_tm, new_sm))

    written_backup: str | None = None
    if pending_updates and not dry_run:
        if backup_path is None:
            ts = utcnow().strftime("%Y%m%dT%H%M%SZ")
            target = Path(tempfile.gettempdir()) / f"pilot-backup-{ts}.json"
        else:
            target = Path(backup_path)
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(json.dumps(backup_rows, ensure_ascii=False, indent=2), encoding="utf-8")
        written_backup = str(target)

        for post, new_tm, new_sm in pending_updates:
            post.travel_meta = new_tm
            post.structured_meta = new_sm
        db.commit()

    return {
        "dry_run": dry_run,
        "updated": len(pending_updates) if not dry_run else 0,
        "would_update": [p.slug for p, _, _ in pending_updates],
        "unchanged": unchanged,
        "missing": missing,
        "backup_path": written_backup,
        "evidence": PILOT_EVIDENCE,
        "todos_by_slug": todos_by_slug,
    }


def _sql_literal(value: str) -> str:
    return "'" + value.replace("'", "''") + "'"


def _supabase_query(project_ref: str, sql: str, read_only: bool = True) -> dict[str, Any]:
    cmd = ["supabase", "db", "query", f"--remote={project_ref}", "--output", "json"]
    cmd.append("--read-only" if read_only else "--yes")
    cmd.append(sql)
    proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        raise RuntimeError((proc.stderr or proc.stdout or "Falha no supabase db query").strip())
    raw = (proc.stdout or "").strip()
    start = raw.find("{")
    if start == -1:
        return {"rows": []}
    return json.loads(raw[start:])


def apply_pilot_supabase(
    project_ref: str,
    backup_path: str | Path | None = None,
    dry_run: bool = False,
) -> dict[str, Any]:
    """Aplica o piloto diretamente no Supabase via CLI oficial com backup prévio."""
    slugs = list(PILOT_POSTS.keys())
    in_clause = ", ".join(_sql_literal(s) for s in slugs)
    data = _supabase_query(
        project_ref,
        f"SELECT id, slug, travel_meta, structured_meta, updated_at FROM posts WHERE slug IN ({in_clause}) ORDER BY id;",
        read_only=True,
    )
    rows = data.get("rows") or []
    by_slug = {r["slug"]: r for r in rows}

    pending_updates: list[tuple[int, str, str, str]] = []
    unchanged: list[str] = []
    missing = [s for s in slugs if s not in by_slug]
    todos_by_slug: dict[str, list[str]] = {}

    for slug, payload in PILOT_POSTS.items():
        row = by_slug.get(slug)
        if not row:
            continue
        new_tm = _canonical_json(payload["travel_meta"])
        new_sm = _canonical_json(payload["structured_meta"])
        todos_by_slug[slug] = missing_structured_fields(payload["structured_meta"])
        if _canonical_json(row.get("travel_meta")) == new_tm and _canonical_json(row.get("structured_meta")) == new_sm:
            unchanged.append(slug)
        else:
            pending_updates.append((int(row["id"]), slug, new_tm, new_sm))

    written_backup: str | None = None
    if pending_updates and not dry_run:
        if backup_path is None:
            ts = utcnow().strftime("%Y%m%dT%H%M%SZ")
            target = Path(tempfile.gettempdir()) / f"pilot-backup-{ts}.json"
        else:
            target = Path(backup_path)
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(json.dumps(rows, ensure_ascii=False, indent=2), encoding="utf-8")
        written_backup = str(target)

        stmts = ["BEGIN;"]
        for post_id, _slug, new_tm, new_sm in pending_updates:
            stmts.append(
                f"UPDATE posts SET travel_meta = {_sql_literal(new_tm)}, "
                f"structured_meta = {_sql_literal(new_sm)} WHERE id = {post_id};"
            )
        stmts.append("COMMIT;")
        _supabase_query(project_ref, "\n".join(stmts), read_only=False)

    return {
        "dry_run": dry_run,
        "target": f"supabase:{project_ref}",
        "updated": len(pending_updates) if not dry_run else 0,
        "would_update": [slug for _, slug, _, _ in pending_updates],
        "unchanged": unchanged,
        "missing": missing,
        "backup_path": written_backup,
        "evidence": PILOT_EVIDENCE,
        "todos_by_slug": todos_by_slug,
    }
