// Sessions in memory, for running locally and for tests.
import type { Store } from './rules.ts';

interface Session { id: string; sender: string; receiver: string | null; size: number; expiresAt: number }

export function memoryStore(): Store {
  const sessions = new Map<string, Session>();
  const connections = new Map<string, Session>();
  const peerOf = (session: Session, connection: string) => (session.sender === connection ? session.receiver : session.sender);

  return {
    async create(id, sender, expiresAt) {
      if (connections.has(sender)) return false;
      const session = { id, sender, receiver: null, size: 0, expiresAt };
      sessions.set(id, session);
      connections.set(sender, session);
      return true;
    },
    async join(id, receiver, now) {
      if (connections.has(receiver)) return 'in-session';
      const session = sessions.get(id);
      if (!session || session.receiver || session.expiresAt <= now) return 'not-found';
      session.receiver = receiver;
      connections.set(receiver, session);
      return { sender: session.sender };
    },
    async count(connection, size, limit, now) {
      const session = connections.get(connection);
      if (!session || session.expiresAt <= now) return 'not-found';
      const peer = peerOf(session, connection);
      if (!peer) return 'not-joined';
      if (session.size + size > limit) return 'limit';
      session.size += size;
      return { peer };
    },
    async end(connection) {
      const session = connections.get(connection);
      if (!session) return { peer: null };
      const peer = peerOf(session, connection);
      sessions.delete(session.id);
      connections.delete(session.sender);
      if (session.receiver) connections.delete(session.receiver);
      return { peer };
    },
  };
}
