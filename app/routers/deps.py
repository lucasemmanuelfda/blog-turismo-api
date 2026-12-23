import secrets

from fastapi import Depends, HTTPException, status
from fastapi.security import HTTPAuthorizationCredentials, HTTPBearer

from app.config import get_settings

security = HTTPBearer(auto_error=False)


def is_admin(credentials: HTTPAuthorizationCredentials | None) -> bool:
    settings = get_settings()
    if not settings.admin_key:
        return False
    cred = credentials.credentials if credentials else ""
    if not cred:
        return False
    return secrets.compare_digest(cred, settings.admin_key)


def require_admin(credentials: HTTPAuthorizationCredentials | None = Depends(security)) -> None:
    settings = get_settings()
    if not settings.admin_key:
        if settings.environment == "production":
            raise HTTPException(
                status_code=status.HTTP_401_UNAUTHORIZED,
                detail="ADMIN_KEY não configurada em produção",
            )
        return
    if is_admin(credentials):
        return
    raise HTTPException(
        status_code=status.HTTP_401_UNAUTHORIZED,
        detail="Credenciais de administrador inválidas",
    )
