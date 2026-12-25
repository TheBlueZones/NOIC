import { describe, expect, it } from 'vitest';
import { NextRequest } from 'next/server';
import { GET } from './route';

describe('GET /api/dashboard/details', () => {
  it('rejects a project-scoped mapper request instead of silently returning global data', async () => {
    const response = await GET(
      new NextRequest(
        'http://localhost/api/dashboard/details?type=mapper-methods&project=gateway'
      )
    );

    expect(response.status).toBe(400);
    await expect(response.json()).resolves.toMatchObject({
      success: false,
      error: expect.stringContaining('Mapper'),
    });
  });
});
