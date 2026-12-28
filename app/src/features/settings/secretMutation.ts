import { hashKey } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
import { type RpcClient, RpcError } from "../../rpc/client";
import type { Methods, PublicKeyStatus, SecretInfo } from "../../rpc/gen/rpc";
import { type MutationAttempt, mutationOptions, newAttempt, resultUncertain } from "../../rpc/mutationAttempt";
import { useRpcSession } from "../../rpc/RpcProvider";
import { useKeptRef } from "../../workbench/kept";
import { afterSaveRead } from "../saveRecheck";

type SecretMutation = "secrets.set" | "secrets.import_key" | "secrets.delete" | "secrets.reset";
type Intent = {
  fingerprint: string;
  attempt: MutationAttempt;
  client: RpcClient;
  empty: boolean;
  check?: {
    list: () => SecretInfo[] | undefined;
    status: () => PublicKeyStatus | undefined;
  };
};

const target = (method: SecretMutation, name?: string) => `${method}:${name ?? ""}`;

// Preserve manual-retry identity without retaining plaintext in TanStack or refs.
export function useSecretMutation() {
  const { client, qc } = useRpcSession();
  // A request for another name cannot settle an unresolved change.
  const unresolved = useKeptRef("secret.intents", new Map<string, Intent>());
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const checkedRequest = (method: SecretMutation, name?: string) => {
    const previous = unresolved.current.get(target(method, name));
    if (!previous?.check || previous.client !== client || client.state !== "ready") return;
    const list = previous.check.list();
    const status = previous.check.status();
    if (!list || !status) return;
    const item = list.find((entry) => entry.name === name);
    const needsKey = status.locked === true || status.keyMismatch === true;
    switch (method) {
      case "secrets.set":
        if (status.locked !== false || status.keyMismatch !== false || (item && item.hasValue !== false)) return;
        break;
      case "secrets.delete":
        if (item?.hasValue !== true) return;
        break;
      case "secrets.reset":
        if (!needsKey && !list.some((entry) => entry.hasValue)) return;
        break;
      case "secrets.import_key":
        if (!needsKey) return;
        break;
    }
    // A new confirmation applies only to the current connection and the metadata it showed.
    const token = hashKey([
      previous.attempt.requestId,
      client.welcomeCount,
      status,
      method === "secrets.reset" ? list : item,
    ]);
    return { token, empty: previous.empty };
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
    const name = "name" in params ? params.name : undefined;
    const key = target(method, name);
    const previous = unresolved.current.get(key);
    const same = previous?.fingerprint === fingerprint && previous.client === client;
    // The list or key status can change while Web Crypto verifies the retyped value.
    if (startNew && (!same || checkedRequest(method, name)?.token !== startNew)) throw new RpcError("cancelled");
    const retry = same && !startNew;
    const intent: Intent = {
      fingerprint,
      attempt: retry ? previous.attempt : newAttempt(client),
      client,
      empty: "value" in params && params.value === "",
    };
    try {
      const options = mutationOptions(client, intent.attempt, retry);
      await client.call(method, JSON.parse(serialized)[1] as Methods[M]["params"], options);
      // A receipt describes a past change. Only a new write supersedes pending changes to the same values.
      if (retry) {
        if (unresolved.current.get(key) === previous) unresolved.current.delete(key);
      } else if (method === "secrets.reset") unresolved.current.clear();
      else if (name !== undefined) {
        unresolved.current.delete(target("secrets.set", name));
        unresolved.current.delete(target("secrets.delete", name));
      } else unresolved.current.delete(key);
      return { lookup: retry };
    } catch (error) {
      if (resultUncertain(error, retry)) {
        if (error instanceof RpcError && error.code === "result_unknown") {
          intent.check = {
            list: afterSaveRead(qc, "secrets.list"),
            status: afterSaveRead(qc, "secrets.status"),
          };
        }
        unresolved.current.set(key, intent);
      } else if (same && unresolved.current.get(key) === previous) unresolved.current.delete(key);
      throw error;
    }
  };
  return { mutateSecret, checkedRequest };
}
