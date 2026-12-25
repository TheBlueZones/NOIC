import { describe, it, expect } from 'vitest';
import { ok, fail, notFound, badRequest, conflict } from '@/lib/api-response';

describe('api-response', () => {
  describe('ok', () => {
    it('should return 200 with success: true and data', async () => {
      const res = ok({ methods: [], total: 0 });
      expect(res.status).toBe(200);
      const body = await res.json();
      expect(body.success).toBe(true);
      expect(body.methods).toEqual([]);
      expect(body.total).toBe(0);
    });

    it('should include warnings when provided', async () => {
      const res = ok({ data: 'test' }, ['warn1', 'warn2']);
      const body = await res.json();
      expect(body.success).toBe(true);
      expect(body.warnings).toEqual(['warn1', 'warn2']);
    });

    it('should not include warnings when empty', async () => {
      const res = ok({ data: 'test' });
      const body = await res.json();
      expect(body.warnings).toBeUndefined();
    });
  });

  describe('fail', () => {
    it('should return 500 by default', async () => {
      const res = fail('something broke');
      expect(res.status).toBe(500);
      const body = await res.json();
      expect(body.success).toBe(false);
      expect(body.error).toBe('something broke');
    });

    it('should support custom status code', async () => {
      const res = fail('service unavailable', 503);
      expect(res.status).toBe(503);
    });
  });

  describe('notFound', () => {
    it('should return 404', async () => {
      const res = notFound('method not found');
      expect(res.status).toBe(404);
      const body = await res.json();
      expect(body.success).toBe(false);
      expect(body.error).toBe('method not found');
    });
  });

  describe('badRequest', () => {
    it('should return 400', async () => {
      const res = badRequest('missing param');
      expect(res.status).toBe(400);
      const body = await res.json();
      expect(body.success).toBe(false);
      expect(body.error).toBe('missing param');
    });
  });

  describe('conflict', () => {
    it('should return 409 with candidates', async () => {
      const candidates = [{ id: 1 }, { id: 2 }];
      const res = conflict('multiple found', candidates);
      expect(res.status).toBe(409);
      const body = await res.json();
      expect(body.success).toBe(false);
      expect(body.error).toBe('multiple found');
      expect(body.candidates).toEqual(candidates);
    });
  });
});
