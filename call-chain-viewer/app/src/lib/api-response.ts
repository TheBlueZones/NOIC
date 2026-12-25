// 统一 API 响应构造函数

import { NextResponse } from 'next/server';

/** 成功响应 */
export function ok<T extends object>(data: T, warnings?: string[]) {
  const body: Record<string, unknown> = { success: true, ...data };
  if (warnings && warnings.length > 0) {
    body.warnings = warnings;
  }
  return NextResponse.json(body);
}

/** 失败响应 */
export function fail(message: string, status = 500) {
  return NextResponse.json(
    { success: false, error: message },
    { status }
  );
}

/** 404 响应 */
export function notFound(message: string) {
  return fail(message, 404);
}

/** 400 响应 */
export function badRequest(message: string) {
  return fail(message, 400);
}

/** 409 响应（多个候选） */
export function conflict<T>(message: string, candidates: T[]) {
  return NextResponse.json(
    { success: false, error: message, candidates },
    { status: 409 }
  );
}
