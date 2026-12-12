import re

from fastapi import APIRouter, Depends, HTTPException, status
from sqlalchemy.orm import Session

from app import crud, schemas
from app.database import get_db

router = APIRouter(prefix="/newsletter", tags=["newsletter"])

_EMAIL_RE = re.compile(r"^[^@\s]+@[^@\s]+\.[^@\s]+$")


@router.post("/subscribe", response_model=schemas.NewsletterSubscribeResponse, status_code=status.HTTP_201_CREATED)
def subscribe_newsletter(
    data: schemas.NewsletterSubscribeRequest,
    db: Session = Depends(get_db),
):
    """Registra inscrição na newsletter mediante aceite explícito LGPD."""
    if not data.consent_lgpd:
        raise HTTPException(
            status_code=status.HTTP_400_BAD_REQUEST,
            detail="Consentimento LGPD obrigatório para receber e-mails.",
        )
    email = (data.email or "").strip().lower()
    if not _EMAIL_RE.match(email):
        raise HTTPException(
            status_code=status.HTTP_422_UNPROCESSABLE_ENTITY,
            detail="Endereço de e-mail inválido.",
        )
    sub = crud.subscribe_newsletter(db, email=email, source_slug=data.source_slug)
    return schemas.NewsletterSubscribeResponse(status="subscribed", email=sub.email)
