import { hashKey } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
import { type RpcClient, RpcError } from "../../rpc/client";
import type { Methods, PublicKeyStatus, SecretInfo, SetSecret } from "../../rpc/gen/rpc";
import { type MutationAttempt, mutationOptions, newAttempt, resultUncertain } from "../../rpc/mutationAttempt";
import { useRpcSession } from "../../rpc/RpcProvider";
import { useKeptRef } from "../../workbench/kept";
import { afterSaveRead } from "../saveRecheck";

type SecretMutation = "secrets.set" | "secrets.import_key" | "secrets.delete" | "secrets.reset";
type Intent = {
  fingerprint: string;
  attempt: MutationAttempt;
  client: RpcClient;
  ambiguous: boolean;
  check?: {
    name: string;
    list: () => SecretInfo[] | undefined;
    status: () => PublicKeyStatus | undefined;
  };
};

// Preserve manual-retry identity without retaining plaintext in TanStack or refs.
export function useSecretMutation() {
  const { client, qc } = useRpcSession();
  const unresolved = useKeptRef<Intent | null>("secret.intent", null);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const checkedRequest = (name: string) => {
    const previous = unresolved.current;
    if (!previous?.check || previous.client !== client || previous.check.name !== name || client.state !== "ready")
      return;
    const list = previous.check.list();
    const status = previous.check.status();
    if (
      !list ||
      status?.locked !== false ||
      status.keyMismatch !== false ||
      list.some((item) => item.name === name && item.hasValue !== false)
    )
      return;
    return previous.attempt.requestId;
  };
  const mutateSecret = async <M extends SecretMutation>(method: M, params: Methods[M]["params"], startNew?: string) => {
    const daemonId = client.daemonId;
    const connection = client.welcomeCount;
    const serialized = hashKey([method, params]);
    const bytes = new TextEncoder().encode(serialized);
    let fingerprint: string;
    try {
      const digest = await crypto.subtle.digest("SHA-256", bytes);
      fingerprint = Array.from(new Uint8Array(digest), (byte) => byte.toString(16).padStart(2, "0")).join("");
    } finally {
      bytes.fill(0);
    }
    if (
      !mounted.current ||
      daemonId !== client.daemonId ||
      connection !== client.welcomeCount ||
      client.state !== "ready"
    )
      throw new RpcError("cancelled");
    const previous = unresolved.current;
    const same = previous?.ambiguous && previous.fingerprint === fingerprint && previous.client === client;
    // The list or key status can change while Web Crypto verifies the retyped value.
    if (startNew && (!same || method !== "secrets.set" || checkedRequest((params as SetSecret).name) !== startNew))
      throw new RpcError("cancelled");
    const retry = same && !startNew;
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
        if (method === "secrets.set" && error instanceof RpcError && error.code === "result_unknown") {
          intent.check = {
            name: (params as SetSecret).name,
            list: afterSaveRead(qc, "secrets.list"),
            status: afterSaveRead(qc, "secrets.status"),
          };
        }
      }
      throw error;
    }
  };
  return { mutateSecret, checkedRequest };
}
