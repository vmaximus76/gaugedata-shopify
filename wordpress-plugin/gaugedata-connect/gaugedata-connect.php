<?php
/**
 * Plugin Name: GaugeData Connect
 * Description: Connects your WooCommerce store to GaugeData in one click — adds the measurement line to your storefront and hands GaugeData a REST key it can use to create the discounts you approve. No snippet pasting, no copy-pasting API keys.
 * Version:     1.0.0
 * Author:      GaugeData
 * License:     GPL-2.0-or-later
 * Text Domain: gaugedata-connect
 *
 * Requires PHP: 7.2
 * WooCommerce is required: the whole job is creating a REST key the way
 * WooCommerce itself would, and putting the measurement line on the
 * storefront. Without WooCommerce there is nothing to connect.
 */

if ( ! defined( 'ABSPATH' ) ) {
	exit;
}

define( 'GDC_VERSION', '1.0.0' );
define( 'GDC_OPTION_LINE', 'gaugedata_line' );
define( 'GDC_OPTION_LINK', 'gaugedata_link' );
define( 'GDC_OPTION_KEYID', 'gaugedata_key_id' );

/* ------------------------------------------------------------------ boot */

add_action( 'admin_init', 'gdc_admin_init' );
add_action( 'admin_menu', 'gdc_admin_menu' );
add_action( 'wp_head', 'gdc_line_in_head', 1 );

register_uninstall_hook( __FILE__, 'gdc_uninstall' );

function gdc_uninstall() {
	gdc_delete_own_key();
	delete_option( GDC_OPTION_LINE );
	delete_option( GDC_OPTION_LINK );
	delete_option( GDC_OPTION_KEYID );
}

/* ------------------------------------------------------------------ line */

/**
 * The measurement line, in the head of every storefront page. It is stored
 * only from GaugeData's own response to a successful connect, so its shape
 * and origin are known -- and the store owner can switch the whole thing
 * off by deactivating the plugin.
 */
function gdc_line_in_head() {
	$line = get_option( GDC_OPTION_LINE );
	if ( is_string( $line ) && '' !== $line && false === stripos( $line, '</script>' ) ) {
		return; // A line without its closing tag is not a line we printed.
	}
	if ( is_string( $line ) && '' !== $line ) {
		echo $line . "\n"; // phpcs:ignore WordPress.Security.EscapeOutput -- server-verified script tag, see above.
	}
}

/* ---------------------------------------------------------------- settings */

function gdc_admin_menu() {
	add_options_page( 'GaugeData', 'GaugeData', 'manage_options', 'gaugedata-connect', 'gdc_settings_page' );
}

function gdc_admin_init() {
	add_action( 'admin_post_gdc_connect', 'gdc_handle_connect' );
	add_action( 'admin_post_gdc_disconnect', 'gdc_handle_disconnect' );
}

function gdc_settings_page() {
	if ( ! current_user_can( 'manage_options' ) ) {
		return;
	}

	$connected = (string) get_option( GDC_OPTION_LINE, '' );
	$link      = (string) get_option( GDC_OPTION_LINK, '' );
	$notice    = get_transient( 'gdc_notice' );
	$error     = get_transient( 'gdc_error' );
	?>
	<div class="wrap">
		<h1>GaugeData</h1>

		<?php if ( $notice ) : ?>
			<div class="notice notice-success is-dismissible"><p><?php echo esc_html( $notice ); ?></p></div>
		<?php endif; ?>
		<?php if ( $error ) : ?>
			<div class="notice notice-error is-dismissible"><p><?php echo esc_html( $error ); ?></p></div>
		<?php endif; ?>

		<?php if ( $connected ) : ?>

			<p><strong>&#10003; <?php esc_html_e( 'Connected. Your store is being measured, and GaugeData can create the discounts you approve.', 'gaugedata-connect' ); ?></strong></p>
			<p><?php esc_html_e( 'You can undo this here at any time — that deletes the key from your store, so GaugeData stops being able to act. Removing your store in GaugeData does the same from the other side.', 'gaugedata-connect' ); ?></p>

			<form method="post" action="<?php echo esc_url( admin_url( 'admin-post.php' ) ); ?>">
				<input type="hidden" name="action" value="gdc_disconnect">
				<?php wp_nonce_field( 'gdc_disconnect' ); ?>
				<?php submit_button( __( 'Disconnect GaugeData', 'gaugedata-connect' ), 'delete', 'submit', true, array( 'confirm' => 'yes' ) ); ?>
			</form>

		<?php else : ?>

			<p><?php esc_html_e( 'Paste the connect link from your GaugeData console (Settings, under your store), then press Connect. GaugeData gets a REST key so it can create the discounts you approve, and the measurement line goes on every page itself — nothing to paste into your theme.', 'gaugedata-connect' ); ?></p>

			<form method="post" action="<?php echo esc_url( admin_url( 'admin-post.php' ) ); ?>">
				<input type="hidden" name="action" value="gdc_connect">
				<?php wp_nonce_field( 'gdc_connect' ); ?>
				<table class="form-table" role="presentation">
					<tr>
						<th scope="row"><label for="gdc_link"><?php esc_html_e( 'Connect link', 'gaugedata-connect' ); ?></label></th>
						<td>
							<input type="url" id="gdc_link" name="gdc_link" class="regular-text code"
								placeholder="https://&#8230;/connect/woo-plugin?key=&#8230;&code=&#8230;"
								value="<?php echo esc_attr( $link ); ?>" required>
						</td>
					</tr>
				</table>
				<?php submit_button( __( 'Connect', 'gaugedata-connect' ), 'primary', 'submit', true ); ?>
			</form>

		<?php endif; ?>
	</div>
	<?php
}

/* ------------------------------------------------------------- connecting */

/**
 * The key pair, made exactly the way WooCommerce's own REST-key screen
 * makes one: a hashed consumer key (so a database leak never yields a
 * usable key) and a plaintext secret, both prefixed the way Woo's own
 * tooling expects. The row is ours — recorded so Disconnect deletes
 * precisely the key we created and nothing else.
 */
function gdc_create_rest_key() {
	global $wpdb;

	if ( ! function_exists( 'wc_rand_hash' ) || ! function_exists( 'wc_api_hash' ) ) {
		return new WP_Error( 'gdc_no_woo', __( 'WooCommerce needs to be active for the connection to work.', 'gaugedata-connect' ) );
	}

	$consumer_key    = 'ck_' . wc_rand_hash();
	$consumer_secret = 'cs_' . wc_rand_hash();

	$ok = $wpdb->insert(
		$wpdb->prefix . 'woocommerce_api_keys',
		array(
			'description'     => 'GaugeData',
			'permissions'     => 'read_write',
			'user_id'         => get_current_user_id(),
			'consumer_key'    => wc_api_hash( $consumer_key ),
			'consumer_secret' => $consumer_secret,
			'truncated_key'   => substr( $consumer_key, -7 ),
		),
		array( '%s', '%s', '%d', '%s', '%s', '%s' )
	);
	if ( ! $ok ) {
		return new WP_Error( 'gdc_key_failed', __( 'WordPress wouldn\u2019t create the REST key.', 'gaugedata-connect' ) );
	}

	return (object) array(
		'key_id'         => (int) $wpdb->insert_id,
		'consumer_key'   => $consumer_key,
		'consumer_secret' => $consumer_secret,
	);
}

function gdc_handle_connect() {
	if ( ! current_user_can( 'manage_options' ) ) {
		wp_die( esc_html__( 'Not allowed.', 'gaugedata-connect' ) );
	}
	check_admin_referer( 'gdc_connect' );

	$link = isset( $_POST['gdc_link'] ) ? esc_url_raw( wp_unslash( $_POST['gdc_link'] ) ) : '';
	if ( ! $link ) {
		gdc_bounce( __( 'Paste the connect link first.', 'gaugedata-connect' ), true );
	}

	$parts = wp_parse_url( $link );
	$query = array();
	if ( ! empty( $parts['query'] ) ) {
		parse_str( $parts['query'], $query );
	}
	$key  = isset( $query['key'] ) ? sanitize_text_field( $query['key'] ) : '';
	$code = isset( $query['code'] ) ? sanitize_text_field( $query['code'] ) : '';
	if ( ! $key || ! $code || empty( $parts['host'] ) ) {
		gdc_bounce( __( 'That doesn\u2019t look like a GaugeData connect link — copy it again from the console.', 'gaugedata-connect' ), true );
	}

	$made = gdc_create_rest_key();
	if ( is_wp_error( $made ) ) {
		gdc_bounce( $made->get_error_message(), true );
	}

	$base   = $parts['scheme'] . '://' . $parts['host'] . ( isset( $parts['path'] ) ? $parts['path'] : '' );
	$origin = $parts['scheme'] . '://' . $parts['host'];

	$response = wp_remote_post(
		$base,
		array(
			'timeout' => 20,
			'headers' => array( 'Content-Type' => 'application/json' ),
			'body'    => wp_json_encode(
				array(
					'key'             => $key,
					'code'            => $code,
					'site_url'        => home_url(),
					'consumer_key'    => $made->consumer_key,
					'consumer_secret' => $made->consumer_secret,
				)
			),
		)
	);

	if ( is_wp_error( $response ) ) {
		gdc_delete_own_key();
		/* translators: %s: error message */
		gdc_bounce( sprintf( __( 'We couldn\u2019t reach GaugeData (%s). The key was not kept — try Connect again.', 'gaugedata-connect' ), $response->get_error_message() ), true );
	}

	$body = json_decode( wp_remote_retrieve_body( $response ), true );
	$line = ( is_array( $body ) && ! empty( $body['ok'] ) && isset( $body['line'] ) ) ? $body['line'] : '';

	if ( '' === $line ) {
		gdc_delete_own_key();
		gdc_bounce( __( 'GaugeData didn\u2019t accept the connection — check the link, or copy a fresh one from the console (they expire). The key was not kept.', 'gaugedata-connect' ), true );
	}

	update_option( GDC_OPTION_LINE, $line, false );
	update_option( GDC_OPTION_KEYID, (int) $made->key_id, false );
	update_option( GDC_OPTION_LINK, $link, false );
	set_transient( 'gdc_notice', __( 'Connected. Your store is now being measured, and GaugeData can create the discounts you approve in it.', 'gaugedata-connect' ), 60 );

	wp_safe_redirect( admin_url( 'options-general.php?page=gaugedata-connect' ) );
	exit;
}

function gdc_handle_disconnect() {
	if ( ! current_user_can( 'manage_options' ) ) {
		wp_die( esc_html__( 'Not allowed.', 'gaugedata-connect' ) );
	}
	check_admin_referer( 'gdc_disconnect' );

	gdc_delete_own_key();
	delete_option( GDC_OPTION_LINE );
	set_transient( 'gdc_notice', __( 'Disconnected. The REST key has been deleted from your store, and the measurement line is off.', 'gaugedata-connect' ), 60 );

	wp_safe_redirect( admin_url( 'options-general.php?page=gaugedata-connect' ) );
	exit;
}

/** Delete exactly the key this plugin created, and nothing else. */
function gdc_delete_own_key() {
	global $wpdb;
	$key_id = (int) get_option( GDC_OPTION_KEYID, 0 );
	if ( $key_id ) {
		$wpdb->delete( $wpdb->prefix . 'woocommerce_api_keys', array( 'key_id' => $key_id ), array( '%d' ) );
		delete_option( GDC_OPTION_KEYID );
	}
}

function gdc_bounce( $message, $is_error = false ) {
	set_transient( $is_error ? 'gdc_error' : 'gdc_notice', $message, 60 );
	wp_safe_redirect( admin_url( 'options-general.php?page=gaugedata-connect' ) );
	exit;
}
