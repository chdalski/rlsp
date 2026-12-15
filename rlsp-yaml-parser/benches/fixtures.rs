// SPDX-License-Identifier: MIT

//! Synthetic YAML fixture generator for benchmarks.
//!
//! Produces deterministic YAML documents at controlled sizes and styles.
//! All generators are pure functions with no I/O.

use std::fmt::Write as _;

// ---------------------------------------------------------------------------
// Size constants
// ---------------------------------------------------------------------------

/// Target ~100 bytes.
pub const TINY_TARGET: usize = 100;
/// Target ~10 KB.
pub const MEDIUM_TARGET: usize = 10_000;
/// Target ~100 KB.
pub const LARGE_TARGET: usize = 100_000;
/// Target ~1 MB.
pub const HUGE_TARGET: usize = 1_000_000;

// ---------------------------------------------------------------------------
// Block-heavy: deeply nested mappings and sequences
// ---------------------------------------------------------------------------

/// Block-heavy YAML: nested mappings of the requested approximate byte count.
#[must_use]
pub fn block_heavy(target_bytes: usize) -> String {
    let mut out = String::with_capacity(target_bytes + 64);
    out.push_str("---\n");
    let mut count = 0usize;
    while out.len() < target_bytes {
        let key = format!("item_{count}");
        let _ = writeln!(
            out,
            "{key}:\n  name: value_{count}\n  enabled: true\n  count: {count}\n  ratio: 0.{count:04}"
        );
        count += 1;
    }
    out
}

/// Block sequence YAML: a sequence of scalar values.
#[must_use]
pub fn block_sequence(target_bytes: usize) -> String {
    let mut out = String::with_capacity(target_bytes + 64);
    out.push_str("---\nitems:\n");
    let mut count = 0usize;
    while out.len() < target_bytes {
        let _ = writeln!(out, "  - item_value_{count}");
        count += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// Flow-heavy: flow mappings and sequences
// ---------------------------------------------------------------------------

/// Flow-heavy YAML: a sequence of flow mapping objects.
#[must_use]
pub fn flow_heavy(target_bytes: usize) -> String {
    let mut out = String::with_capacity(target_bytes + 64);
    out.push_str("---\nitems:\n");
    let mut count = 0usize;
    while out.len() < target_bytes {
        let _ = writeln!(
            out,
            "  - {{name: value_{count}, enabled: true, count: {count}}}"
        );
        count += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// Scalar-heavy: many scalars with varied styles
// ---------------------------------------------------------------------------

/// Scalar-heavy YAML: many mapping entries with different scalar styles.
#[must_use]
pub fn scalar_heavy(target_bytes: usize) -> String {
    let mut out = String::with_capacity(target_bytes + 64);
    out.push_str("---\n");
    let mut count = 0usize;
    while out.len() < target_bytes {
        match count % 4 {
            0 => {
                let _ = writeln!(out, "plain_{count}: plain scalar value {count}");
            }
            1 => {
                let _ = writeln!(out, "quoted_{count}: \"double quoted value {count}\"");
            }
            2 => {
                let _ = writeln!(out, "single_{count}: 'single quoted value {count}'");
            }
            _ => {
                let _ = writeln!(
                    out,
                    "literal_{count}: |\n  first line of block scalar {count}\n  second line"
                );
            }
        }
        count += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// Mixed: blend of block, flow, and scalar content
// ---------------------------------------------------------------------------

/// Mixed YAML: interleaved block and flow constructs.
#[must_use]
pub fn mixed(target_bytes: usize) -> String {
    let mut out = String::with_capacity(target_bytes + 64);
    out.push_str("---\n");
    let mut count = 0usize;
    while out.len() < target_bytes {
        match count % 3 {
            0 => {
                let _ = writeln!(
                    out,
                    "block_{count}:\n  key: value_{count}\n  nested:\n    deep: true"
                );
            }
            1 => {
                let _ = writeln!(out, "flow_{count}: [a_{count}, b_{count}, c_{count}]");
            }
            _ => {
                let _ = writeln!(out, "scalar_{count}: plain text value number {count}");
            }
        }
        count += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// Named sizes using the style functions
// ---------------------------------------------------------------------------

/// Tiny fixture (~100 bytes).
#[must_use]
pub fn tiny() -> String {
    mixed(TINY_TARGET)
}

/// Medium fixture (~10 KB).
#[must_use]
pub fn medium() -> String {
    mixed(MEDIUM_TARGET)
}

/// Large fixture (~100 KB).
#[must_use]
pub fn large() -> String {
    mixed(LARGE_TARGET)
}

/// Huge fixture (~1 MB).
#[must_use]
pub fn huge() -> String {
    mixed(HUGE_TARGET)
}

// ---------------------------------------------------------------------------
// Realistic: what users' files hold
// ---------------------------------------------------------------------------

/// The number of services in [`realistic`]; sized to the order of [`medium`].
const REALISTIC_SERVICES: usize = 24;

/// A deployment-like document that holds what users' files hold.
///
/// It has what the generated styles and the Kubernetes manifest lack: comments
/// on their own line and after a value, blank lines, folded block scalars,
/// non-ASCII text, an anchor with aliases, and one flow sequence on a line
/// longer than 1024 bytes. It also has literal block scalars, quoted scalars,
/// flow collections, and mappings nested four deep. It is a copy of the
/// realistic input of the `rlsp-yaml` benches: the two crates package their
/// bench fixtures separately.
#[must_use]
pub fn realistic() -> String {
    let mut out = String::from(
        "# Betriebskonfiguration für die Dienste — generated, do not edit.\n\
         defaults: &defaults\n  restart: always\n  retries: 3\n\n\
         services:\n",
    );
    for i in 0..REALISTIC_SERVICES {
        write_realistic_service(&mut out, i);
        if i == REALISTIC_SERVICES / 2 {
            write_long_line(&mut out);
        }
    }
    out
}

fn write_realistic_service(out: &mut String, i: usize) {
    let _ = write!(
        out,
        "  # Dienst {i}: überwacht die Größe der Warteschlange\n\
         \x20 service{i}:\n\
         \x20   image: \"registry.example/app{i}:1.{i}\"  # pinned\n\
         \x20   description: Größe und Änderung – Dienst {i}\n\
         \x20   policy: *defaults\n\
         \x20   env:\n\
         \x20     - name: MODE\n\
         \x20       value: production\n\
         \n\
         \x20     - name: GRUSS\n\
         \x20       value: 'schöne Grüße'\n\
         \x20   script: |\n\
         \x20     set -e\n\
         \x20     echo \"début {i}\"\n\
         \n\
         \x20     exit 0\n\
         \x20   notes: >-\n\
         \x20     folded text on the first line\n\
         \x20     and a second line with ümlaut\n\
         \x20   ports: [80, 443, {port}]\n\
         \x20   labels: {{tier: backend, team: \"kärnten\"}}\n\
         \x20   resources:\n\
         \x20     limits:\n\
         \x20       cpu: 500m\n\
         \x20       memory: 256Mi\n\
         \n",
        port = 8000 + i,
    );
}

/// One flow sequence on a single line of more than 1024 bytes, some of its
/// items non-ASCII.
fn write_long_line(out: &mut String) {
    out.push_str("  matrix: [");
    for j in 0..120 {
        let _ = write!(out, "größe{j}, item{j}, ");
    }
    out.push_str("ende]\n\n");
}

// ---------------------------------------------------------------------------
// Real-world: Kubernetes Deployment manifest (~3 KB)
// ---------------------------------------------------------------------------

/// A realistic Kubernetes Deployment manifest (~3 KB).
///
/// Hardcoded string literal — deterministic and representative of real LSP input.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "large hardcoded fixture; splitting would obscure the YAML structure"
)]
pub fn kubernetes_deployment() -> String {
    r#"apiVersion: apps/v1
kind: Deployment
metadata:
  name: web-frontend
  namespace: production
  labels:
    app: web-frontend
    version: "1.4.2"
    tier: frontend
    managed-by: helm
  annotations:
    deployment.kubernetes.io/revision: "3"
    kubectl.kubernetes.io/last-applied-configuration: |
      {"apiVersion":"apps/v1","kind":"Deployment"}
    prometheus.io/scrape: "true"
    prometheus.io/port: "8080"
    prometheus.io/path: /metrics
spec:
  replicas: 3
  selector:
    matchLabels:
      app: web-frontend
      tier: frontend
  strategy:
    type: RollingUpdate
    rollingUpdate:
      maxSurge: 1
      maxUnavailable: 0
  template:
    metadata:
      labels:
        app: web-frontend
        version: "1.4.2"
        tier: frontend
      annotations:
        checksum/config: "abc123def456"
    spec:
      serviceAccountName: web-frontend-sa
      securityContext:
        runAsNonRoot: true
        runAsUser: 1000
        fsGroup: 2000
      affinity:
        podAntiAffinity:
          preferredDuringSchedulingIgnoredDuringExecution:
            - weight: 100
              podAffinityTerm:
                labelSelector:
                  matchExpressions:
                    - key: app
                      operator: In
                      values:
                        - web-frontend
                topologyKey: kubernetes.io/hostname
      containers:
        - name: web-frontend
          image: registry.example.com/web-frontend:1.4.2
          imagePullPolicy: IfNotPresent
          ports:
            - name: http
              containerPort: 8080
              protocol: TCP
            - name: metrics
              containerPort: 9090
              protocol: TCP
          env:
            - name: APP_ENV
              value: production
            - name: LOG_LEVEL
              value: info
            - name: DATABASE_URL
              valueFrom:
                secretKeyRef:
                  name: db-credentials
                  key: connection-string
            - name: REDIS_HOST
              valueFrom:
                configMapKeyRef:
                  name: redis-config
                  key: host
            - name: POD_NAME
              valueFrom:
                fieldRef:
                  fieldPath: metadata.name
            - name: POD_NAMESPACE
              valueFrom:
                fieldRef:
                  fieldPath: metadata.namespace
          resources:
            requests:
              cpu: 100m
              memory: 128Mi
            limits:
              cpu: 500m
              memory: 512Mi
          livenessProbe:
            httpGet:
              path: /healthz
              port: http
              scheme: HTTP
            initialDelaySeconds: 15
            periodSeconds: 20
            timeoutSeconds: 5
            failureThreshold: 3
            successThreshold: 1
          readinessProbe:
            httpGet:
              path: /readyz
              port: http
              scheme: HTTP
            initialDelaySeconds: 5
            periodSeconds: 10
            timeoutSeconds: 3
            failureThreshold: 3
            successThreshold: 1
          volumeMounts:
            - name: config-volume
              mountPath: /etc/app/config
              readOnly: true
            - name: tmp-dir
              mountPath: /tmp
            - name: cache-dir
              mountPath: /var/cache/app
      volumes:
        - name: config-volume
          configMap:
            name: web-frontend-config
            items:
              - key: app.yaml
                path: app.yaml
              - key: logging.yaml
                path: logging.yaml
        - name: tmp-dir
          emptyDir: {}
        - name: cache-dir
          emptyDir:
            sizeLimit: 256Mi
      imagePullSecrets:
        - name: registry-credentials
      terminationGracePeriodSeconds: 30
"#
    .to_owned()
}
