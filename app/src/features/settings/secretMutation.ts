import { hashKey } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
import { type RpcClient, RpcError } from "../../rpc/client";
import type { Methods } from "../../rpc/gen/rpc";
import { type MutationAttempt, mutationOptions, newAttempt, resultUncertain } from "../../rpc/mutationAttempt";
import { useRpc } from "../../rpc/RpcProvider";

type SecretMutation = "secrets.set" | "secrets.import_key" | "secrets.delete" | "secrets.reset";
type Intent = {
  fingerprint: string;
  attempt: MutationAttempt;
  client: RpcClient;
  ambiguous: boolean;
};

// Preserve manual-retry identity without retaining plaintext in TanStack or refs.
export function useSecretMutation() {
  const client = useRpc();
  const unresolved = useRef<Intent | null>(null);
  useEffect(
    () => () => {
      unresolved.current = null;
    },
    [],
  );
  return async <M extends SecretMutation>(method: M, params: Methods[M]["params"]) => {
    const daemonId = client.daemonId;
    const serialized = hashKey([method, params]);
    const bytes = new TextEncoder().encode(serialized);
    let fingerprint: string;
    try {
      const digest = await crypto.subtle.digest("SHA-256", bytes);
      fingerprint = Array.from(new Uint8Array(digest), (byte) => byte.toString(16).padStart(2, "0")).join("");
    } finally {
      bytes.fill(0);
    }
    if (daemonId !== client.daemonId) throw new RpcError("cancelled");
    const previous = unresolved.current;
    const retry = previous?.ambiguous && previous.fingerprint === fingerprint && previous.client === client;
    const intent: Intent = {
      fingerprint,
      attempt: retry ? previous.attempt : newAttempt(client),
      client,
      ambiguous: !!retry,
    };
    unresolved.current = intent;
    try {
      const options = mutationOptions(client, intent.attempt, !!retry);
      const result = await client.call(method, JSON.parse(serialized)[1] as Methods[M]["params"], options);
      if (unresolved.current === intent) unresolved.current = null;
      return result;
    } catch (error) {
      if (unresolved.current === intent) {
        if (resultUncertain(error)) intent.ambiguous = true;
        else unresolved.current = null;
      }
      throw error;
    }
  };
}
